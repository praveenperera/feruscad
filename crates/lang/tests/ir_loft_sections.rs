//! Which sizes the sections of a captured loft follow, and which ones the capture says it lost
use feruscad::Printer;
use feruscad_files::parametric::{
    Formula, IntentKind, ItemId, Key, Outcome, ParametricModel, Transfer,
};
use feruscad_lang::{
    parametric::{Capture, lower_at, lower_part_at, part_key},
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

/// Wheels from a helper whose sections lose `reach`, beside a plate
fn wheels(build: &str) -> String {
    format!(
        r#"//! Wheels from one helper
fn wheel(reach: Length, aside: Length) -> Result<Solid> {{
    let foot = reach - 4mm
    let half = acos(foot / reach) / 3
    let sections = for level in 0..=2 {{
        let corners = for n in 0..8 {{
            let turn = 45deg * n + 5deg * level
            [polar(foot, angle: turn - half), polar(reach, angle: turn), polar(foot, angle: turn + half)]
        }}
        section(polygon(corners: corners.flat())?, on: GROUND.moved(Z * (6mm * level))?)
    }}
    loft(sections)?.moved(X * aside)
}}
fn build() -> Result<Design> {{
    let reach = 20mm
    let plate = rectangle(width: 30mm, height: 20mm)?.extrude(5mm)?.moved(X * 120mm)?
    {build}
}}"#
    )
}

fn is_lost_size(own: &&Transfer) -> bool {
    (own.what, own.outcome) == (IntentKind::Equations, Outcome::Fixed)
}

/// Each part that a capture of the whole design says lost sizes, with these sizes
fn losses_by_part(source: &str) -> Vec<(String, String)> {
    let model = match captured(source) {
        Capture::Complete(model) => model,
        Capture::Partial(partial) => partial.into_partial_model(),
    };
    let all = model.transfers();
    let lost = all.iter().filter(is_lost_size).map(|own| {
        assert!(matches!(own.of, ItemId::Part(_)), "{own:?}");
        let (_, names) = own.why.split_once("present values of ").unwrap();
        (model.name_of(own.of).unwrap(), names.replace('`', ""))
    });
    lost.collect()
}

/// The parts that a capture of the whole design says lost `reach`
fn parts_with_a_loss(source: &str) -> Vec<String> {
    let lost = losses_by_part(source).into_iter().map(|(part, names)| {
        assert_eq!(names, "reach", "{part}");
        part
    });
    lost.collect()
}

/// How often the capture of one part says that it lost a size, and whether it lost anything else
fn losses_of(source: &str, part: &str) -> (usize, bool) {
    let source = Source::new("loft.fcad", source);
    let printer = Printer::unmeasured();
    let read: feruscad_lang::ReadFile<'_> = &|_| unreachable!();
    let capture = lower_part_at(&source, key("model"), key(part), &[], &printer, read).unwrap();
    let Capture::Partial(partial) = capture else {
        return (0, false);
    };
    let all = partial.omissions();
    let sizes = all.iter().filter(is_lost_size).count();
    (sizes, sizes < all.len())
}

#[test]
fn each_part_loses_the_sizes_of_its_own_loft() {
    let source = wheels(
        r#"let a = wheel(reach: reach, aside: 0mm)?
    let b = wheel(reach: reach, aside: 60mm)?
    design(parts: [part("a", a)?, part("b", b)?, part("plate", plate)?])"#,
    );
    assert_eq!(parts_with_a_loss(&source), ["a", "b"]);
    assert_eq!(losses_of(&source, "a"), (1, false));
    assert_eq!(losses_of(&source, "b"), (1, false));
    assert_eq!(losses_of(&source, "plate"), (0, false));
}

#[test]
fn a_loft_written_inside_the_design_is_no_loss_of_other_parts() {
    let source = wheels(
        r#"design(parts: [part("wheel", wheel(reach: reach, aside: 0mm)?)?, part("plate", plate)?])"#,
    );
    assert_eq!(parts_with_a_loss(&source), ["wheel"]);
    assert_eq!(losses_of(&source, "wheel"), (1, false));
    assert_eq!(losses_of(&source, "plate"), (0, false));
}

#[test]
fn parts_that_share_a_loft_share_its_loss() {
    let source = wheels(
        r#"let wheel = wheel(reach: reach, aside: 0mm)?
    let cut = wheel.cut(cylinder(radius: 3mm, height: 40mm, at: (0mm, 0mm, 0mm))?)?
    design(parts: [part("whole", wheel)?, part("bored", cut.moved(X * 60mm)?)?, part("plate", plate)?])"#,
    );
    assert_eq!(parts_with_a_loss(&source), ["bored", "whole"]);
    assert_eq!(losses_of(&source, "whole"), (1, false));
    assert_eq!(losses_of(&source, "bored"), (1, false));
    assert_eq!(losses_of(&source, "plate"), (0, false));
}

#[test]
fn a_loft_in_a_loop_is_one_loss_of_its_part() {
    let source = wheels(
        r#"let all = for n in 0..3 { wheel(reach: reach, aside: 30mm * n)? }
    design(parts: [part("row", join_all(all)?)?, part("plate", plate)?])"#,
    );
    assert_eq!(parts_with_a_loss(&source), ["row"]);
    assert_eq!(losses_of(&source, "row"), (1, false));
    assert_eq!(losses_of(&source, "plate"), (0, false));
}

#[test]
fn a_loft_that_no_part_uses_loses_nothing() {
    let source = wheels(
        r#"let unused = wheel(reach: reach, aside: 0mm)?
    design(parts: [part("plate", plate)?])"#,
    );
    assert_eq!(parts_with_a_loss(&source), [""; 0]);
    assert_eq!(losses_of(&source, "plate"), (0, false));
}

/// Spikes with three walls, where `half` turns the upper section, and `width` is an input
fn spikes(build: &str) -> String {
    format!(
        r#"//! Spikes from one helper
/// Width of the row
input width: Length = 42mm in 40mm..=44mm
fn spike(size: Length, half: Angle) -> Result<Solid> {{
    let sections = for level in 0..=1 {{
        let corners = for n in 0..3 {{ polar(size, angle: 120deg * n + half * level) }}
        section(polygon(corners: corners)?, on: GROUND.moved(Z * (10mm * level))?)
    }}
    loft(sections)
}}
fn with_spike(half: Angle, others: List<Solid>) -> Result<List<Solid>> {{
    Ok(others.concat([spike(size: 20mm, half: half)?]))
}}
fn checked(half: Angle) -> Result<Angle> {{ Ok(half) }}
fn build() -> Result<Design> {{
    let tall = 10mm
    let each = 3mm
    {build}
}}"#
    )
}

/// A design of one spike whose upper section turns by `half`
fn spike(sizes: &str, half: &str) -> String {
    let build = format!(
        r#"{sizes}
    design(parts: [part("spike", spike(size: 20mm, half: {half})?)?])"#
    );
    spikes(&build)
}

fn losses<const N: usize>(all: [(&str, &str); N]) -> Vec<(String, String)> {
    all.map(|(part, names)| (part.to_owned(), names.to_owned()))
        .into()
}

#[test]
fn a_call_inside_the_arguments_of_the_same_helper_keeps_its_own_losses() {
    let lossy = "asin(each / tall)";
    for (outer, inner, expected) in [
        (lossy, "30deg", losses([("outer", "tall, each")])),
        ("30deg", lossy, losses([("inner", "tall, each")])),
        ("30deg", "20deg", losses([])),
        (
            lossy,
            lossy,
            losses([("inner", "tall, each"), ("outer", "tall, each")]),
        ),
    ] {
        let source = spikes(&format!(
            r#"let all = with_spike(half: {outer}, others: with_spike(half: {inner}, others: [])?)?
    design(parts: [part("inner", all[0])?, part("outer", all[1])?])"#
        ));
        assert_eq!(losses_by_part(&source), expected, "{outer}, {inner}");
    }
}

#[test]
fn calls_after_each_other_keep_their_own_losses() {
    let lossy = "asin(each / tall)";
    for (first, second, lost) in [(lossy, "30deg", "first"), ("30deg", lossy, "second")] {
        let source = spikes(&format!(
            r#"let first = spike(size: 20mm, half: {first})?
    let second = spike(size: 20mm, half: {second})?
    design(parts: [part("first", first)?, part("second", second)?])"#
        ));
        assert_eq!(losses_by_part(&source), losses([(lost, "tall, each")]));
    }
}

#[test]
fn a_loop_variable_loses_what_the_ends_of_its_range_lost() {
    for range in [
        "first..=4",
        "0..first",
        "start..start + first",
        "start - first..start",
    ] {
        let source = spikes(&format!(
            r#"let first = round(tall / each)
    let start = floor(width / 10mm)
    let all = for n in {range} {{ spike(size: 5mm * (n + 1), half: 30deg)? }}
    design(parts: [part("row", join_all(all)?)?])"#
        ));
        let expected = losses([("row", "tall, each")]);
        assert_eq!(losses_by_part(&source), expected, "{range}");
    }
}

#[test]
fn a_name_that_takes_a_result_keeps_its_losses() {
    let source = spikes(
        r#"let own = match checked(asin(each / tall)) {
        Ok(half) => spike(size: 20mm, half: half)?
        Err(_) => return Err(fault("no angle"))
    }
    design(parts: [part("spike", own)?])"#,
    );
    assert_eq!(losses_by_part(&source), losses([("spike", "tall, each")]));
}

#[test]
fn a_number_of_corners_loses_the_fixed_sizes_that_it_follows() {
    for corner in [
        "polar(20mm, angle: 90deg * n)",
        "[polar(20mm, angle: 90deg * n)]",
    ] {
        let flat = if corner.starts_with('[') {
            ".flat()"
        } else {
            ""
        };
        let source = |by: &str| {
            spikes(&format!(
                r#"let ten = 10mm
    let count = floor(width / {by})
    let corners = for n in 0..count {{ {corner} }}
    let sections = for level in 0..=1 {{
        section(polygon(corners: corners{flat})?, on: GROUND.moved(Z * (10mm * level))?)
    }}
    design(parts: [part("block", loft(sections)?)?])"#
            ))
        };
        let expected = losses([("block", "ten")]);
        assert_eq!(losses_by_part(&source("ten")), expected, "{corner}");
        assert_eq!(losses_by_part(&source("10mm")), losses([]), "{corner}");
    }
}

#[test]
fn a_comparison_with_one_result_for_all_inputs_loses_its_fixed_sizes() {
    for (sizes, condition, names) in [
        ("let limit = 3mm", "width > limit", "limit"),
        ("let limit = 3mm", "width / 2 > limit", "limit"),
        ("let limit = 90mm", "width * 2 <= limit", "limit"),
        ("let share = width / each", "share > 2", "each"),
    ] {
        let half = format!("if {condition} {{ 15deg }} else {{ 10deg }}");
        let expected = losses([("spike", names)]);
        assert_eq!(
            losses_by_part(&spike(sizes, &half)),
            expected,
            "{condition}"
        );
    }
    for condition in ["width / 2 > 3mm", "width > limit", "width / 2 > limit / 2"] {
        let half = format!("if {condition} {{ 15deg }} else {{ 10deg }}");
        complete(&spike("let limit = 42mm", &half));
    }
}

#[test]
fn an_angle_between_fixed_directions_loses_their_sizes() {
    let half = "direction(toward: (tall, each, 0mm))?.angle_to(X)";
    let expected = losses([("spike", "tall, each")]);
    assert_eq!(losses_by_part(&spike("", half)), expected);
}

#[test]
fn a_whole_number_never_follows_a_distance_that_a_nested_call_hides() {
    let plate = |raw: &str, below: &str| {
        format!(
            r#"//! A plate with steps
fn steps(raw: Number, below: Int) -> Int {{ below + floor(raw) }}
fn build() -> Result<Design> {{
    let count = steps(raw: {raw}, below: {below})
    let plate = rectangle(width: 30mm, height: 20mm)?.extrude(1mm * count)?
    let other = rectangle(width: 30mm, height: 20mm)?.extrude(1mm)?.moved(X * 40mm)?
    design(parts: [part("plate", plate)?, part("other", other)?])
}}"#
        )
    };
    let whole = "hypot(3mm, 4mm) / 1mm";
    let inner = "steps(raw: 2.5, below: 0)";
    complete(&plate("2.5", inner));
    for below in ["0", inner] {
        let all = lost(&plate(whole, below));
        assert!(
            all.iter().any(|own| own.outcome == Outcome::Unsupported),
            "{below}: {all:?}"
        );
    }
}

#[test]
fn a_branch_that_is_not_selected_loses_nothing() {
    let of = |large: bool| {
        let build = r#"let half = 5deg
    let ring = if large { ring(n: 12, half: asin(each / tall)) } else { ring(n: 8, half: half) }
    let sections = for level in 0..=1 {
        section(polygon(corners: ring)?, on: GROUND.moved(Z * (10mm * level))?)
    }
    design(parts: [part("block", loft(sections)?)?])"#;
        let own = format!(
            "/// The larger ring\ninput large: Bool = {large}\n\
             fn ring(n: Int, half: Angle) -> List<Point2> {{\n\
             for i in 0..n {{ polar(20mm, angle: 360deg / n * i + half) }}\n}}\n/// Width"
        );
        spikes(build).replacen("/// Width", &own, 1)
    };
    assert_eq!(losses_by_part(&of(false)), losses([]));
    assert_eq!(losses_of(&of(false), "block").0, 0);
    assert_eq!(losses_by_part(&of(true)), losses([("block", "tall, each")]));
}

#[test]
fn a_way_to_unroll_a_loop_that_fails_loses_nothing() {
    let source = |stop: &str| {
        spikes(&format!(
            r#"let start = floor(width / each)
    let stop = {stop}
    let corners = for n in start..stop {{ [polar(20mm, angle: 90deg * n)] }}
    let sections = for level in 0..=1 {{
        section(polygon(corners: corners.flat())?, on: GROUND.moved(Z * (10mm * level))?)
    }}
    design(parts: [part("block", loft(sections)?)?])"#
        ))
    };
    assert_eq!(losses_by_part(&source("start + 4")), losses([]));
    let lossy = source("start + round(tall / 2.5mm)");
    assert_eq!(losses_by_part(&lossy), losses([("block", "tall")]));
}

#[test]
fn a_value_that_nothing_reads_loses_nothing() {
    let source = |read: &str| {
        let helper = format!(
            "fn turn(limit: Angle, half: Angle) -> Angle {{\n\
             let most = acos(each_of(limit))\n{read}\n}}\n\
             fn each_of(limit: Angle) -> Number {{ limit / 90deg }}\nfn build()"
        );
        let half = "turn(limit: asin(each / tall), half: 30deg)";
        spike("", half).replacen("fn build()", &helper, 1)
    };
    assert_eq!(losses_by_part(&source("half")), losses([]));
    for read in ["limit", "most"] {
        let expected = losses([("spike", "tall, each")]);
        assert_eq!(losses_by_part(&source(read)), expected, "{read}");
    }
}

#[test]
fn each_item_of_a_written_tuple_keeps_its_own_losses() {
    let lossy = losses([("spike", "tall, each")]);
    for (half, expected) in [("half", lossy), ("other", losses([]))] {
        let names = "let (half, other) = (asin(each / tall), 30deg)";
        assert_eq!(losses_by_part(&spike(names, half)), expected, "{half}");
        let helper = format!(
            "fn turn(each: Length, tall: Length) -> Angle {{\n{names}\n{half}\n}}\nfn build()"
        );
        let source = spike("", "turn(each: each, tall: tall)");
        let source = source.replacen("fn build()", &helper, 1);
        assert_eq!(losses_by_part(&source), expected, "{half} of a helper");
    }
}
