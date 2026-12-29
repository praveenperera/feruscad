//! Printer rules, symbolic loft sections and single-body kernel features.
#![cfg(not(target_arch = "wasm32"))]

// The workspace project crate depends on the SDK for its tests. Exercise its
// actual disk and model codecs here without adding a package dependency.
#[path = "../../project/src"]
#[allow(
    dead_code,
    unused_imports,
    unfulfilled_lint_expectations,
    reason = "the project library is a private module here, so its public exports and documentation lints differ"
)]
mod feruscad_project {
    pub(crate) mod archive;
    pub(crate) mod artifact;
    pub(crate) mod digest;
    pub(crate) mod disk;
    pub(crate) mod file_name;
    pub(crate) mod json;
    pub(crate) mod ledger;
    pub(crate) mod limits;
    pub(crate) mod manifest;
    pub(crate) mod model;
    pub(crate) mod open;
    pub(crate) mod project;
    pub(crate) mod report;
    pub(crate) mod save;
    pub(crate) mod verification;
}
// The project modules refer to each other through crate::.
use feruscad_project::disk::{open_project, save_project};
use feruscad_project::project::{Project, ProjectParts, Sources};
use feruscad_project::*;

#[path = "sdk_parametric_core/fixtures.rs"]
#[allow(
    dead_code,
    reason = "only the Wave 2E fixtures use the archive callback"
)]
mod fixtures;

use feruscad::{
    Design, Fit, Formula, Loop, Name, ParamScope, ParametricModel, Part, Plane, Point3, Printer,
    Solid, Status, mm,
};

fn reopen(model: &ParametricModel) -> ParametricModel {
    let entry = "main.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(entry, [("main.fcad".parse().unwrap(), b"// SDK".to_vec())]).unwrap(),
        model: model.clone(),
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.fcadproj");
    save_project(&project, &path).unwrap();
    let back = open_project(&path).unwrap().project;
    assert_eq!(model.parts(), back.model().parts());
    assert_eq!(model.parameters(), back.model().parameters());
    back.model().clone()
}

#[test]
fn wave_features_rebuild_after_edits() {
    for &kind in fixtures::WAVE {
        eprintln!("{kind:?}");
        fixtures::wave_replay(kind, |model| reopen(&model));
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
