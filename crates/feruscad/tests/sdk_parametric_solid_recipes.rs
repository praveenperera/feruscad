//! Printer rules, symbolic loft sections and single-body kernel features.
#![cfg(not(target_arch = "wasm32"))]

#[path = "sdk_parametric_core/archive_helper.rs"]
mod archive_helper;
use archive_helper::*;

#[path = "sdk_parametric_core/fixtures.rs"]
#[allow(
    dead_code,
    reason = "only the kinds that recipes hold use the archive callback"
)]
mod fixtures;

use feruscad::{
    Design, Fit, Formula, Loop, Name, ParamScope, ParametricModel, Part, Plane, Point3, Printer,
    Solid, Status, mm,
};

#[test]
fn recipes_rebuild_after_edits() {
    for &kind in fixtures::RECIPE_KINDS {
        eprintln!("{kind:?}");
        fixtures::recipe_replay(kind, |model| reopen(&model));
    }
}

fn parity(model: &ParametricModel, expected: &Solid) {
    let rebuilt = model.rebuild().unwrap();
    let actual = &rebuilt.parts()[0].single_body().unwrap().solid;
    assert!((actual.volume() - expected.volume().in_mm3()).abs() < 1e-5);
    assert!(
        actual
            .bounds()
            .low
            .distance_to(expected.bounds().low().into())
            < 1e-6
    );
    assert!(
        actual
            .bounds()
            .high
            .distance_to(expected.bounds().high().into())
            < 1e-6
    );
    assert!(
        rebuilt
            .model()
            .requirements()
            .all(|(_, s)| *s == Status::Measured)
    );
}

fn invalidated(model: &ParametricModel) {
    assert!(model.requirements().len() > 0);
    assert!(model.requirements().all(|(_, s)| matches!(
        s,
        Status::Invalidated {
            held_before: true,
            ..
        }
    )));
}

#[test]
fn recalibration_and_nominal_edits_are_independent() {
    let printer = Printer::unmeasured().with_nozzle(mm(0.6)).unwrap();
    let mut scope = ParamScope::new();
    let nominal = scope.declare("nominal", mm(6.), mm(2.)..=mm(12.)).unwrap();
    let hole = scope.printer_hole("hole", &printer, &nominal).unwrap();
    let gap = scope.printer_gap("gap", &printer, Fit::Sliding).unwrap();
    let radius = scope.derive("radius", &hole / 2. + &gap).unwrap();
    let solid = Solid::cylinder_dim(&radius, mm(10.), Point3::ORIGIN).unwrap();
    let design = Design::new(
        &printer,
        vec![Part::new("tool", &solid).unwrap()],
        vec![],
        vec![],
    )
    .unwrap()
    .with_parameters(&scope)
    .unwrap();
    let model = design.to_parametric().unwrap().into_complete().unwrap();
    let model = reopen(&model);
    let mut profile = model.printer().unwrap();
    assert_eq!(profile.nozzle, 0.6);
    assert_eq!(profile.layer_height, printer.first_layer().in_mm());
    assert_eq!(
        model.parameters().printer_rule(gap.key()).unwrap().fit(),
        Some("sliding")
    );
    assert_eq!(
        model
            .parameters()
            .printer_rule(hole.key())
            .unwrap()
            .nominal(),
        Some(&Formula::of(nominal.key()))
    );
    let direct = |p: &Printer, d: f64| {
        Solid::cylinder(
            p.hole(mm(d)) / 2. + p.gap(Fit::Sliding),
            mm(10.),
            Point3::ORIGIN,
        )
        .unwrap()
    };
    parity(&model, &direct(&printer, 6.));
    let changed = model
        .rebuild()
        .unwrap()
        .model()
        .with_parameter(nominal.key(), Formula::mm(8.))
        .unwrap();
    invalidated(&changed);
    parity(&changed, &direct(&printer, 8.));
    profile.hole_compensation = 0.4;
    profile.sliding = 0.25;
    let calibrated = changed
        .rebuild()
        .unwrap()
        .model()
        .with_printer(profile)
        .unwrap();
    invalidated(&calibrated);
    let other = printer
        .with_hole_allowance(mm(0.4))
        .unwrap()
        .with_gap(Fit::Sliding, mm(0.25))
        .unwrap();
    parity(&calibrated, &direct(&other, 8.));
}

#[test]
fn funnel_keeps_height_and_both_diameters() {
    let mut scope = ParamScope::new();
    let mut driver = |name, value| scope.declare(name, mm(value), mm(1.)..=mm(80.)).unwrap();
    let outlet = driver("outlet", 10.);
    let inlet = driver("inlet", 40.);
    let height = driver("height", 25.);
    let funnel = Solid::loft_dim(
        &[
            (
                Loop::circle_dim(&outlet / 2.).unwrap().drawing(),
                Plane::ground().into(),
            ),
            (
                Loop::circle_dim(&inlet / 2.).unwrap().drawing(),
                Plane::level_dim(&height).unwrap(),
            ),
        ],
        &Default::default(),
    )
    .unwrap();
    let mut model = funnel
        .to_parametric_in(&Name::new("funnel").unwrap(), &scope)
        .unwrap()
        .into_complete()
        .unwrap();
    model = reopen(&model);
    assert_eq!(model.parameters().formulas().len(), 3);
    parity(&model, &funnel);
    for (key, value, a, b, h) in [
        (height.key(), 32., 10., 40., 32.),
        (inlet.key(), 50., 10., 50., 32.),
        (outlet.key(), 12., 12., 50., 32.),
    ] {
        model = model
            .rebuild()
            .unwrap()
            .model()
            .with_parameter(key, Formula::mm(value))
            .unwrap();
        invalidated(&model);
        let direct = Solid::loft(
            &[
                (Loop::circle(mm(a / 2.)).unwrap().drawing(), Plane::ground()),
                (
                    Loop::circle(mm(b / 2.)).unwrap().drawing(),
                    Plane::level(mm(h)).unwrap(),
                ),
            ],
            &Default::default(),
        )
        .unwrap();
        parity(&model, &direct);
    }
}

#[test]
fn unsupported_options_are_not_replaced_by_defaults() {
    let name = Name::new("test").unwrap();
    let stock = fixtures::plate();
    let font = feruscad::Font::parse(include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf"))
        .unwrap();
    let text = font
        .draw_with(
            "H",
            mm(5.),
            &feruscad::TextOptions {
                letter_spacing: mm(0.3),
                ..Default::default()
            },
        )
        .unwrap();
    let skin = stock
        .skin_at(fixtures::at(0., 0., 5.), feruscad::Direction::Y)
        .unwrap();
    assert!(
        stock
            .raised(&text, &skin, mm(1.))
            .unwrap()
            .to_parametric(&name)
            .is_err()
    );
    let frame = Solid::frame(
        &[feruscad::Bar::new(
            Point3::ORIGIN,
            fixtures::at(12., 0., 0.),
            mm(1.),
        )],
        &feruscad::FrameOptions {
            ball: Some(mm(2.)),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(frame.to_parametric(&name).is_err());
}

#[test]
fn rack_keeps_count_and_backlash_formulas() {
    let mut scope = ParamScope::new();
    let teeth = scope.declare_count("teeth", 20, 18..=30).unwrap();
    let play = scope.declare("play", mm(0.1), mm(0.05)..=mm(0.2)).unwrap();
    let solid = Solid::gear_drive_dim(&teeth, 12., mm(2.), mm(3.), &play * 2.).unwrap();
    let model = solid
        .to_parametric_in(&Name::new("rack").unwrap(), &scope)
        .unwrap()
        .into_complete()
        .unwrap();
    assert!(
        model
            .with_parameter(teeth.key(), Formula::number(22.5))
            .is_err()
    );
    let edited = model
        .with_parameter(teeth.key(), Formula::number(22.))
        .unwrap()
        .with_parameter(play.key(), Formula::mm(0.15))
        .unwrap();
    parity(
        &edited,
        &Solid::gear_drive(22, 12, mm(2.), mm(3.), mm(0.3)).unwrap(),
    );
}

#[test]
fn split_and_text_keep_their_expressions_on_edited_stock() {
    let mut scope = ParamScope::new();
    let size = scope.declare("size", mm(2.), mm(1.)..=mm(3.)).unwrap();
    let plate = fixtures::plate();
    let split = plate
        .halved_dim(Plane::level_dim(&size / 2.).unwrap())
        .unwrap()
        .back
        .unwrap();
    let name = Name::new("edited").unwrap();
    let edit = |solid: &Solid| {
        solid
            .to_parametric_in(&name, &scope)
            .unwrap()
            .into_complete()
            .unwrap()
            .with_parameter(size.key(), Formula::mm(3.))
            .unwrap()
    };
    let expected = plate
        .halved(Plane::level(mm(1.5)).unwrap())
        .unwrap()
        .back
        .unwrap();
    parity(&edit(&split), &expected);

    let skin = plate
        .skin_at(fixtures::at(-4., -4., 5.), feruscad::Direction::Y)
        .unwrap();
    let font = feruscad::Font::parse(include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf"))
        .unwrap();
    let raised = |text| plate.raised(&text, &skin, mm(0.8)).unwrap();
    let solid = raised(font.draw_dim("H", &size * 2.).unwrap());
    parity(&edit(&solid), &raised(font.draw("H", mm(6.)).unwrap()));
}

#[test]
fn indexed_frame_and_bar_follow_the_same_moving_joint() {
    let mut scope = ParamScope::new();
    let x = scope.declare("span", mm(10.), mm(8.)..=mm(22.)).unwrap();
    let a = Point3::ORIGIN;
    let joint = feruscad::DimPoint3::new(&x, mm(0.), mm(0.));
    let end = feruscad::DimPoint3::new(&x, mm(12.), mm(0.));
    let bar = Solid::bar_dim(a, &joint, mm(1.)).unwrap();
    let frame = Solid::frame_dim(&[a.into(), joint, end], &[(0, 1), (1, 2)], mm(1.)).unwrap();
    let edit = |solid: &Solid| {
        solid
            .to_parametric_in(&Name::new("span").unwrap(), &scope)
            .unwrap()
            .into_complete()
            .unwrap()
            .with_parameter(x.key(), Formula::mm(15.))
            .unwrap()
    };
    let b = fixtures::at(15., 0., 0.);
    let c = fixtures::at(15., 12., 0.);
    let first = feruscad::Bar::new(a, b, mm(1.));
    parity(&edit(&bar), &first.solid().unwrap());
    parity(
        &edit(&frame),
        &Solid::frame(
            &[first, feruscad::Bar::new(b, c, mm(1.))],
            &Default::default(),
        )
        .unwrap(),
    );
}

#[test]
fn a_rounded_pipe_that_ends_where_it_starts_keeps_its_corner() {
    let mut scope = ParamScope::new();
    let bend = scope.declare("bend", mm(3.), mm(1.)..=mm(6.)).unwrap();
    let section = Loop::circle(mm(0.6)).unwrap().drawing();
    let corners = [(0., 0.), (20., 0.), (20., 16.), (0., 16.), (0., 0.)];
    let corners = corners.map(|(x, y)| fixtures::at(x, y, 0.).into());
    let ring = Solid::rounded_pipe_along(&corners, &bend, &section).unwrap();
    let model = ring
        .to_parametric_in(&Name::new("ring").unwrap(), &scope)
        .unwrap()
        .into_complete()
        .unwrap();
    parity(&model, &ring);
    let edited = model.with_parameter(bend.key(), Formula::mm(5.)).unwrap();
    let fresh = Solid::rounded_pipe_along(&corners, mm(5.), &section).unwrap();
    assert!((fresh.volume() - ring.volume()).in_mm3().abs() > 0.1);
    parity(&reopen(&edited), &fresh);
}

#[test]
fn texts_share_one_font_input() {
    use feruscad_files::parametric::ContentInput;
    let bytes = include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf");
    let draw = |text| {
        let font = feruscad::Font::parse(bytes).unwrap();
        font.draw(text, mm(5.)).unwrap()
    };
    let plate = fixtures::plate();
    let skin = |x| {
        let place = fixtures::at(x, 0., 5.);
        plate.skin_at(place, feruscad::Direction::Y).unwrap()
    };
    let solid = plate
        .raised(&draw("H"), &skin(-10.), mm(1.))
        .unwrap()
        .raised(&draw("L"), &skin(4.), mm(1.))
        .unwrap();
    let model = reopen(&fixtures::capture(&solid));
    let contents: Vec<_> = model.parameters().contents().collect();
    let [(name, ContentInput::Font(font))] = contents[..] else {
        panic!("expected one font: {contents:?}")
    };
    assert_eq!(font.bytes(), bytes);
    let digest = name.as_str().strip_prefix("font_").unwrap();
    assert!(digest.len() >= 8 && digest.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(
        fixtures::capture(&solid)
            .parameters()
            .contents()
            .next()
            .unwrap()
            .0,
        name
    );
    parity(&model, &solid);
}
