//! Which sizes the sections of a captured loft follow, and which ones the capture says it lost
use feruscad::Printer;
use feruscad_files::parametric::{Formula, IntentKind, Key, Outcome, ParametricModel, Transfer};
use feruscad_lang::{
    parametric::{Capture, lower_at, part_key},
    source::Source,
};
use feruscad_units::Quantity;

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

fn captured(source: &str) -> Capture {
    let source = Source::new("loft.fcad", source);
    let printer = Printer::unmeasured();
    lower_at(&source, key("model"), &[], &printer, &|_| unreachable!()).unwrap()
}

fn complete(source: &str) -> ParametricModel {
    let capture = captured(source).into_complete();
    capture.unwrap_or_else(|partial| panic!("{:?}", partial.omissions()))
}

fn lost(source: &str) -> Vec<Transfer> {
    let partial = captured(source).into_complete().expect_err("a loss");
    partial.omissions().to_vec()
}

/// The sizes that the only loss of a capture names
fn lost_sizes(source: &str) -> Vec<String> {
    let all = lost(source);
    let [loss] = all.as_slice() else {
        panic!("{all:?}")
    };
    let expected = (IntentKind::Equations, Outcome::Fixed);
    assert_eq!((loss.what, loss.outcome), expected, "{loss:?}");
    let (_, names) = loss.why.split_once("present values of ").unwrap();
    names
        .split(", ")
        .map(|name| name.trim_matches('`').to_owned())
        .collect()
}

fn volume(model: &ParametricModel) -> f64 {
    let built = model.rebuild().unwrap();
    let part = built.part(&key("wheel")).unwrap();
    part.single_body().unwrap().solid.volume()
}

/// A wheel with eight teeth that turn from section to section, where `half` states the angle from
/// the middle of a tooth to its foot
fn wheel(sizes: &str, half: &str) -> String {
    format!(
        r#"//! A wheel with turning teeth
fn tooth(reach: Length, foot: Length, half: Angle, turn: Angle) -> List<Point2> {{
    [polar(foot, angle: turn - half), polar(reach, angle: turn), polar(foot, angle: turn + half)]
}}
fn build() -> Result<Design> {{
    let reach = 20mm
    let depth = 4mm
    let lead = 12mm
    let foot = reach - depth
    {sizes}
    let sections = for level in 0..=3 {{
        let corners = for n in 0..8 {{
            tooth(reach: reach, foot: foot, half: {half}, turn: 45deg * n + 5deg * level)
        }}
        section(polygon(corners: corners.flat())?, on: GROUND.moved(Z * (lead / 3 * level))?)
    }}
    design(parts: [part("wheel", loft(sections)?)?])
}}"#
    )
}

#[test]
fn sections_follow_sizes_through_formulas_that_a_model_has() {
    let model = complete(&wheel("let half = 15deg", "half"));
    let before = volume(&model);
    for name in ["reach", "depth", "lead", "half"] {
        let own = model.parameters().value(&key(name)).unwrap();
        let more = Quantity::new(own.value * 1.1, own.dimension);
        let edited = model.with_parameter(&key(name), Formula::value(more));
        let after = volume(&edited.unwrap());
        assert!((after - before).abs() > 1e-3 * before, "{name}: {after}");
    }
}

#[test]
fn sizes_behind_an_inverse_angle_are_lost() {
    // `lead` only places the sections, and still does
    for (half, sizes) in [
        ("acos(foot / reach) / 2", &["reach", "depth", "foot"][..]),
        ("asin(depth / reach)", &["reach", "depth"]),
        ("atan2(depth, foot)", &["reach", "depth", "foot"]),
        ("atan(depth / foot)", &["reach", "depth", "foot"]),
    ] {
        assert_eq!(lost_sizes(&wheel("", half)), sizes, "{half}");
    }
}

#[test]
fn a_named_result_keeps_its_name_and_loses_what_it_is_made_of() {
    let source = wheel("let half = atan2(depth, foot)", "half");
    assert_eq!(lost_sizes(&source), ["reach", "depth", "foot"]);
    let model = captured(&source)
        .into_complete()
        .unwrap_err()
        .into_partial_model();
    assert!(model.parameters().value(&key("half")).is_ok());
}

#[test]
fn a_size_that_only_picks_a_value_is_lost() {
    let source = wheel(
        "let limit = 3mm",
        "if depth > limit { 15deg } else { 10deg }",
    );
    assert_eq!(lost_sizes(&source), ["depth", "limit"]);
}

#[test]
fn a_size_that_is_only_checked_is_not_lost() {
    let source = wheel(
        r#"let widest = 30mm
    ensure(reach < widest, "the wheel has to fit")?"#,
        "15deg",
    );
    complete(&source);
}

#[test]
fn a_long_sum_loses_the_sizes_in_it() {
    let sum = "(for n in 0..40 with all = 15deg { all + depth / reach * 0.01deg })";
    assert_eq!(lost_sizes(&wheel("", sum)), ["reach", "depth"]);
}

#[test]
fn the_same_formula_elsewhere_is_no_loss_of_the_loft() {
    let source = wheel(
        "let unused = acos(foot / reach)\n    let half = 15deg",
        "half",
    );
    complete(&source);
}
