//! Coverage and counterexamples for a check of declared ranges.

#[path = "shared/folder.rs"]
mod folder;

use folder::{Folder, assert_has};
use serde_json::{Value, json};

const DISCRETE: &str = r#"
enum Style { Plain, Wide }
/// Number of holes
input holes: Int = 1 in 1..=4
/// Depth style
input style: Style = .Plain
/// Raise the top for a rib
input rib: Bool = false

fn build() -> Result<Design> {
    let depth = if style == .Wide { 12mm } else { 10mm }
    let height = if rib { 6mm } else { 5mm }
    let width = 10mm + holes * 1mm
    design(parts: [part("a", box(width, depth: depth, height: height, center: (0mm, 0mm, height / 2))?)?])
}
"#;

const CONTINUOUS: &str = r#"
/// Width of the part
input width: Length = 10mm in 10mm..=18mm

fn build() -> Result<Design> {
    design(parts: [part("a", box(width, depth: 10mm, height: 5mm, center: (0mm, 0mm, 2.5mm))?)?])
}
"#;

fn check(folder: &Folder, extra: &[&str]) -> (i32, Value) {
    let args = ["check", "model.fcad", "--json"];
    let (exit, text) = folder.told(&[args.as_slice(), extra].concat());
    (
        exit,
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}: {text}")),
    )
}

fn regions<'a>(result: &'a Value, status: &str) -> &'a [Value] {
    result["ranges"][status]
        .as_array()
        .unwrap_or_else(|| panic!("{result}"))
}

#[test]
fn exhausts_the_discrete_product_and_reports_an_exact_remainder() {
    let folder = Folder::new("all-discrete", &[("model.fcad", DISCRETE)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 0, "{report}");
    assert_eq!(report["ranges"]["all_proven"], true);
    assert_eq!(report["ranges"]["builds"], 16);
    assert_eq!(regions(&report, "proven").len(), 16);
    let cases: std::collections::BTreeSet<_> = regions(&report, "proven")
        .iter()
        .map(|region| {
            let axes = &region["region"];
            (
                axes[0]["low"].as_str().unwrap(),
                axes[1]["choices"][0].as_str().unwrap(),
                axes[2]["choices"][0].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(cases.len(), 16);

    let (exit, limited) = check(&folder, &["--ranges", "--builds", "1"]);
    assert_eq!(exit, 1, "{limited}");
    assert_eq!(limited["ranges"]["all_proven"], false);
    assert_eq!(regions(&limited, "proven").len(), 1);
    let rest = regions(&limited, "open");
    assert_eq!(rest.len(), 3);
    assert_eq!(rest.last().unwrap()["region"][0]["low"], "2");
    assert_eq!(rest.last().unwrap()["region"][0]["high"], "4");

    let (_, none) = check(&folder, &["--all-sizes", "--builds", "0"]);
    assert_eq!(none["ranges"]["builds"], 0);
    assert_eq!(regions(&none, "open").len(), 1);
}

#[test]
fn checks_input_rules_for_each_assignment() {
    let model = DISCRETE.replace("fn build", "require !rib || holes < 4\n\nfn build");
    let folder = Folder::new("range-rules", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    assert_eq!(regions(&report, "proven").len(), 14);
    let failed = regions(&report, "failed");
    assert_eq!(failed.len(), 2);
    for region in failed {
        let witness = &region["counterexamples"][0];
        assert_eq!(witness["problems"][0]["code"], "broken_rule");
        assert_eq!(witness["inputs"][0]["value"], "4");
        assert_eq!(witness["inputs"][2]["value"], "true");
    }
}

#[test]
fn raises_the_region_budget_for_explicit_build_limits() {
    let model = CONTINUOUS
        .replace(
            "input width: Length = 10mm in 10mm..=18mm",
            "input steps: Int = 1 in 1..=2049",
        )
        .replace(
            "    design(parts:",
            "    let width = 10mm + steps * 0.001mm\n    design(parts:",
        );
    let folder = Folder::new("large-discrete", &[("model.fcad", &model)]);
    let (exit, report) = check(
        &folder,
        &["--all-sizes", "--builds", "2049", "--seconds", "60"],
    );
    let ranges = &report["ranges"];
    assert_eq!(ranges["builds"], 2049, "{:?}", regions(&report, "open"));
    assert_eq!(exit, 0);
    assert_eq!(ranges["all_proven"], true);
    assert_eq!(regions(&report, "proven").len(), 2049);
    assert!(regions(&report, "open").is_empty());
}

#[test]
fn finds_an_interior_integer_that_breaks_geometry() {
    let model = DISCRETE.replace("10mm + holes * 1mm", "if holes == 3 { -1mm } else { 10mm }");
    let folder = Folder::new("integer-hole", &[("model.fcad", &model)]);
    assert_eq!(check(&folder, &["--ends"]).0, 0);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    assert_eq!(report["ranges"]["all_proven"], false);
    assert_eq!(regions(&report, "proven").len(), 12);
    let failed = regions(&report, "failed");
    assert_eq!(failed.len(), 4);
    for region in failed {
        let witness = &region["counterexamples"][0];
        assert_eq!(witness["inputs"][0], json!({"name": "holes", "value": "3"}));
        assert!(
            !witness["problems"][0]["reason"]
                .as_str()
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn proves_a_wall_bound_and_samples_its_geometry() {
    let model = CONTINUOUS.replace("fn build() -> Result<Design> {",
        "let hole = 4mm\nfn build() -> Result<Design> {\n    let wall: Length = (width - hole) / 2\n    ensure(wall > 2mm && wall.squared() > 4mm2, \"the hole needs a wall\")?");
    let folder = Folder::new("proven-wall", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 0, "{report}");
    assert_eq!(report["ranges"]["all_proven"], false);
    assert!(regions(&report, "proven").is_empty());
    let sampled = regions(&report, "sampled");
    assert_eq!(sampled.len(), 4);
    for region in sampled {
        assert_eq!(region["guards"][0]["verdict"], "proven", "{report}");
        assert_eq!(region["samples"], 3);
    }
}

#[test]
fn samples_a_division_with_an_unsupported_numerator_and_a_nonzero_divisor() {
    let model = CONTINUOUS
        .replace(
            "fn build() -> Result<Design> {",
            "/// Raise the part\ninput tall: Bool = false\n\nfn build() -> Result<Design> {\n    let height = if tall { 8mm } else { 6mm }\n    let half = height / 2",
        )
        .replace("height: 5mm, center: (0mm, 0mm, 2.5mm)", "height: height, center: (0mm, 0mm, half)");
    let folder = Folder::new("known-divisor", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    let open = regions(&report, "open");
    assert!(open.is_empty(), "{:?}", open.first());
    assert_eq!(exit, 0, "{report}");
    let sampled = regions(&report, "sampled");
    assert_eq!(sampled.len(), 8);
    assert!(
        sampled
            .iter()
            .all(|region| region["guards"] == json!([]) && region["samples"] == 3)
    );
}

#[test]
fn reports_the_unknown_divisor_in_a_chain_of_divisions() {
    let model = CONTINUOUS.replace(
        "    design(parts:",
        "    let divisor = if width > 14mm { 1 } else { 2 }\n    let width = width / divisor / 2\n    design(parts:",
    );
    let folder = Folder::new("unknown-divisor", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    assert!(regions(&report, "failed").is_empty());
    let open = regions(&report, "open");
    assert_eq!(open.len(), 64);
    for region in open {
        let guards = region["guards"].as_array().unwrap();
        assert_eq!(guards.len(), 1, "{region}");
        assert_eq!(guards[0]["condition"], "width / divisor", "{region}");
        assert_eq!(guards[0]["verdict"], "open", "{region}");
        assert_eq!(region["samples"], 3);
    }
}

#[test]
fn leaves_a_divisor_whose_bound_contains_zero_open() {
    let model = CONTINUOUS.replace("fn build() -> Result<Design> {",
        "fn build() -> Result<Design> {\n    let ratio = 1mm / (width - width + 0.001mm)\n    ensure(ratio > 0, \"positive ratio\")?");
    let folder = Folder::new("open-division", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    assert_eq!(report["ranges"]["all_proven"], false);
    assert!(regions(&report, "proven").is_empty());
    assert!(regions(&report, "sampled").is_empty());
    assert!(regions(&report, "failed").is_empty());
    assert_eq!(regions(&report, "open").len(), 64);
    for region in regions(&report, "open") {
        assert_eq!(region["guards"][0]["verdict"], "open");
        assert_eq!(region["samples"], 3);
    }
}

#[test]
fn leaves_division_open_after_an_unsupported_boolean_operand() {
    let model = CONTINUOUS.replace(
        "fn build() -> Result<Design> {",
        "enum Mode { A, B }\n/// Select the build mode\ninput mode: Mode = .A\n\nfn build() -> Result<Design> {",
    );
    for operator in ["&&", "||"] {
        let model = model.replace(
            "    design(parts:",
            &format!(
                "    let active = (mode == .A) {operator} (1mm / (width - 13.7mm) > 0)\n    let width = if active {{ width + 1mm }} else {{ width }}\n    design(parts:"
            ),
        );
        let folder = Folder::new("boolean-divisor", &[("model.fcad", &model)]);
        let (exit, report) = check(&folder, &["--all-sizes"]);
        assert_eq!(exit, 1, "{report}");
        assert!(regions(&report, "failed").is_empty(), "{report}");
        assert!(!regions(&report, "sampled").is_empty(), "{report}");
        let open = regions(&report, "open");
        assert_eq!(open.len(), 2, "{report}");
        for region in open {
            assert_eq!(region["guards"][0]["condition"], "1mm / (width - 13.7mm)");
            assert_eq!(region["guards"][0]["verdict"], "open");
            assert_eq!(region["samples"], 3);
        }
    }
}

#[test]
fn leaves_a_remainder_with_a_possible_zero_divisor_open() {
    let model = CONTINUOUS.replace(
        "    design(parts:",
        "    let rest = width % (width - 13.7mm)\n    let width = width + rest\n    design(parts:",
    );
    let folder = Folder::new("open-remainder", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    assert!(regions(&report, "failed").is_empty(), "{report}");
    assert!(!regions(&report, "sampled").is_empty(), "{report}");
    let open = regions(&report, "open");
    assert_eq!(open.len(), 1, "{report}");
    assert_eq!(
        open[0]["guards"][0]["condition"],
        "width % (width - 13.7mm)"
    );
    assert_eq!(open[0]["guards"][0]["verdict"], "open");
    assert_eq!(open[0]["samples"], 3);
}

#[test]
fn samples_a_remainder_with_an_unsupported_numerator_and_a_nonzero_divisor() {
    let model = CONTINUOUS.replace(
        "    design(parts:",
        "    let length = if width < 14mm { width } else { width + 1mm }\n    let rest = length % 2mm\n    let width = width + rest\n    design(parts:",
    );
    let folder = Folder::new("known-remainder-divisor", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 0, "{report}");
    assert!(regions(&report, "open").is_empty(), "{report}");
    assert_eq!(regions(&report, "sampled").len(), 4, "{report}");
}

#[test]
fn records_a_singularity_as_a_concrete_failure() {
    let model = CONTINUOUS.replace("fn build() -> Result<Design> {",
        "fn build() -> Result<Design> {\n    ensure((1mm / (width - 14mm)).abs() > 0, \"finite positive ratio\")?");
    let folder = Folder::new("zero-division", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    let witness = &regions(&report, "failed")[0]["counterexamples"][0];
    assert_eq!(witness["inputs"][0]["value"], "14mm");
    assert_eq!(witness["problems"][0]["code"], "not_finite");
    assert!(
        regions(&report, "open")
            .iter()
            .any(|r| r["guards"][0]["verdict"] == "open")
    );
}

#[test]
fn subdivision_finds_and_bounds_an_interior_refusal() {
    let model = CONTINUOUS.replace("fn build() -> Result<Design> {",
        "fn build() -> Result<Design> {\n    ensure((width - 12mm).abs() > 0.4mm, \"the hole meets the boss\")?");
    let folder = Folder::new("bumps-cross", &[("model.fcad", &model)]);
    assert_eq!(check(&folder, &["--ends"]).0, 0);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    let failed = regions(&report, "failed");
    assert!(
        failed
            .iter()
            .any(|region| region["guards"][0]["verdict"] == "refuted")
    );
    assert!(
        failed.iter().any(
            |region| region["counterexamples"]
                .as_array()
                .unwrap()
                .iter()
                .any(|witness| {
                    witness["inputs"][0]["value"] == "12mm"
                        && witness["problems"][0]["reason"] == "the hole meets the boss"
                })
        ),
        "{report}"
    );
}

#[test]
fn samples_geometry_at_corners_and_midpoints_until_the_budget_ends() {
    let folder = Folder::new("sampled-geometry", &[("model.fcad", CONTINUOUS)]);
    let (exit, report) = check(&folder, &["--all-sizes", "--seconds", "5"]);
    assert_eq!(exit, 0, "{report}");
    assert_eq!(report["ranges"]["builds"], 12);
    assert_eq!(report["ranges"]["all_proven"], false);
    assert!(regions(&report, "proven").is_empty());
    assert!(regions(&report, "open").is_empty());
    let sampled = regions(&report, "sampled");
    assert_eq!(sampled.len(), 4);
    assert_eq!(sampled[0]["region"][0]["includes_low"], true);
    assert_eq!(sampled[1]["region"][0]["includes_low"], false);
    assert_eq!(
        sampled[0]["region"][0]["high"],
        sampled[1]["region"][0]["low"]
    );

    let (exit, limited) = check(&folder, &["--all-sizes", "--builds", "4"]);
    assert_eq!(exit, 1, "{limited}");
    assert_eq!(limited["ranges"]["builds"], 4);
    assert_eq!(regions(&limited, "sampled").len(), 1);
    assert_eq!(regions(&limited, "open").len(), 2);
    assert_eq!(regions(&limited, "open")[0]["samples"], 1);
    let (exit, text) = folder.told(&["check", "model.fcad", "--all-sizes", "--builds", "4"]);
    assert_eq!(exit, 1);
    assert_has(
        &text,
        &[
            "0 proven, 1 sampled, 0 failed, 2 open",
            "build budget reached",
        ],
    );
}

#[test]
fn samples_an_interior_geometry_failure_with_no_scalar_guard() {
    let model = CONTINUOUS.replace(
        "box(width,",
        "box(width: if width > 10.5mm && width < 11.5mm { -1mm } else { width },",
    );
    let folder = Folder::new("geometry-interior", &[("model.fcad", &model)]);
    assert_eq!(check(&folder, &["--ends"]).0, 0);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    assert_eq!(
        regions(&report, "failed")[0]["counterexamples"][0]["inputs"][0]["value"],
        "11mm"
    );
}

#[test]
fn leaves_a_division_used_as_a_dimension_open() {
    let model = CONTINUOUS.replace(
        "    design(parts:",
        "    let scale = 1mm / (width - width + 0.001mm)\n    let width = width * scale / 1000\n    design(parts:",
    );
    let folder = Folder::new("open-dimension", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    assert!(regions(&report, "failed").is_empty());
    let open = regions(&report, "open");
    assert_eq!(open.len(), 64);
    assert!(
        open.iter()
            .all(|region| { region["guards"][0]["verdict"] == "open" && region["samples"] == 3 })
    );
}

#[test]
fn a_shared_time_limit_leaves_the_unvisited_cases_open() {
    let model = CONTINUOUS.replace(
        "input width: Length = 10mm in 10mm..=18mm",
        "input rounds: Int = 300000 in 300000..=300001",
    ).replace(
        "    design(parts:",
        "    for i in 0..rounds {\n        let _ = sphere(radius: 10mm, center: (0mm, 0mm, 1mm * i))?\n    }\n    let width = 10mm\n    design(parts:",
    );
    let folder = Folder::new("range-time", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes", "--seconds", "1"]);
    assert_eq!(exit, 1, "{report}");
    assert!(regions(&report, "failed").is_empty());
    assert!(
        regions(&report, "open")
            .iter()
            .any(|region| region["reason"] == "time budget reached")
    );
    assert!(report["ranges"]["builds"].as_u64().unwrap() <= 1);
}

fn proofs(model: &str, count: usize, name: &str) {
    let folder = Folder::new(name, &[("model.fcad", model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 0, "{report}");
    assert_eq!(report["ranges"]["all_proven"], false);
    let sampled = regions(&report, "sampled");
    assert_eq!(sampled.len(), 4, "{report}");
    for region in sampled {
        assert_eq!(region["evidence"], "sampled");
        let guards = region["guards"].as_array().unwrap();
        assert_eq!(guards.len(), count, "{region}");
        for g in guards {
            assert_eq!(g["verdict"], "proven", "{g}");
            assert_eq!(g["evidence"], "proof", "{g}");
            assert_eq!(g["reason"], Value::Null);
        }
    }
    let (exit, text) = folder.told(&["check", "model.fcad", "--all-sizes"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(&text, &["Sampled", "(proven), evidence proof"]);
}

#[test]
fn bounds_the_modeled_part_and_the_gap_after_placement() {
    proofs(
        r#"
/// Width
input width: Length = 12mm in 10mm..=18mm
fn build() -> Result<Design> {
    let block = box(height: 5mm, center: (0mm, 0mm, 2.5mm), depth: 8mm, width)?
    let left = part("left", block)?
    let peg = cylinder(height: 6mm, radius: width / 4, at: (0mm, 0mm, 0mm))?
    let right = part("right", peg, place: (20mm, 0mm, 0mm))?
    let extent = left.bounds()
    require extent.low().x >= -9mm && extent.high().z == 5mm, "outside"
    require left.size().x <= 18mm
    ensure(left.box_gap(right)? > 6mm, "too close")?
    require right.volume() > 100mm3 && right.volume() < 400mm3
    design(parts: [left, right], requirements: [
        fits_in(left, printer.bed())?,
        right.volume_at_least(100mm3)?,
        volume_at_most(left, 800mm3)?
    ])
}
"#,
        7,
        "range-assembly",
    );
}

#[test]
fn bounds_translated_extrusions_and_their_union() {
    proofs(
        r#"
/// Width
input width: Length = 14mm in 12mm..=16mm
fn build() -> Result<Design> {
    let bar = rectangle(height: 10mm, width: width)?.extrude(4mm)?
    let cap = circle(radius: width / 5)?.extrude(6mm)?.moved((2mm, 0mm, 2mm))?
    let joined = bar.join(cap)?
    require joined.bounds().high().z < 9mm && joined.size().x < 17mm
    require joined.volume() > 400mm3 && joined.volume() < 900mm3
    let p = part("bar", joined)?
    design(parts: [p], requirements: [fits_in(p, printer.bed())?])
}
"#,
        3,
        "range-join",
    );
}

#[test]
fn a_failed_center_keeps_the_valid_widths() {
    let model = CONTINUOUS.replace("10mm..=18mm", "1mm..=100mm").replace(
        "    design(",
        "    ensure(width < 50mm, \"too wide\")?\n    design(",
    );
    let folder = Folder::new("failed-center", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    assert!(
        regions(&report, "sampled").iter().any(|region| {
            region["region"][0]["low"] == "1mm" && region["guards"][0]["verdict"] == "proven"
        }),
        "{report}"
    );
    let failed = regions(&report, "failed");
    assert!(!failed.is_empty());
    for region in failed {
        assert_ne!(region["region"][0]["low"], "1mm");
    }
    let centers = failed
        .iter()
        .flat_map(|region| region["counterexamples"].as_array().unwrap())
        .filter(|witness| witness["inputs"][0]["value"] == "50.5mm")
        .count();
    assert_eq!(centers, 1);

    // the first box uses the remaining build before the search reaches the center again
    let (exit, limited) = check(&folder, &["--all-sizes", "--builds", "2"]);
    assert_eq!(exit, 1, "{limited}");
    assert_eq!(limited["ranges"]["builds"], 2);
    let failed = regions(&limited, "failed");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["region"][0]["high"], "50.5mm");
    assert_eq!(
        failed[0]["counterexamples"][0]["inputs"][0]["value"],
        "50.5mm"
    );
    assert_eq!(failed[0]["stopped"], "build budget reached");
}

#[test]
fn an_undecided_center_does_not_hide_wider_failures() {
    let model = CONTINUOUS.replace("10mm..=18mm", "1mm..=100mm").replace(
        "    design(",
        r#"    ensure(width < 60mm, "too wide")?
    let rounds = if width == 50.5mm { 9000000 } else { 1 }
    for i in 0..rounds { let _x = i }
    design("#,
    );
    let folder = Folder::new("undecided-center", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    assert!(
        regions(&report, "open").iter().any(|region| {
            let witness = &region["undecided"][0];
            witness["inputs"][0]["value"] == "50.5mm"
                && witness["problems"][0]["code"] == "too_many_steps"
        }),
        "{report}"
    );
    assert!(
        regions(&report, "failed").iter().any(|region| {
            region["counterexamples"]
                .as_array()
                .unwrap()
                .iter()
                .any(|witness| {
                    witness["inputs"][0]["value"] == "100mm"
                        && witness["problems"][0]["reason"] == "too wide"
                })
        }),
        "{report}"
    );
}

#[test]
fn reports_an_interior_overhang_with_its_exact_inputs() {
    let model = r#"
/// Angle of the plate
input angle: Angle = 0deg in 0deg..=90deg
fn build() -> Result<Design> {
    let block = box(width: 10mm, depth: 10mm, height: 5mm, center: (0mm, 0mm, 2.5mm))?
    let plate = block.moved(turn(angle, around: Z))?
    require plate.size().x <= 14.14213mm, "the corner sticks out"
    design(parts: [part("plate", plate)?])
}
"#;
    let folder = Folder::new("range-turn", &[("model.fcad", model)]);
    for angle in ["angle=0deg", "angle=90deg"] {
        let (exit, report) = check(&folder, &[angle]);
        assert_eq!(exit, 0, "{report}");
    }
    let (exit, report) = check(&folder, &["--all-sizes", "--builds", "1"]);
    assert_eq!(exit, 1, "{report}");
    let witness = &regions(&report, "failed")[0]["counterexamples"][0];
    assert_eq!(
        witness["inputs"][0],
        json!({"name":"angle","value":"45deg"})
    );
    assert_eq!(witness["problems"][0]["reason"], "the corner sticks out");
}

#[test]
fn an_unbounded_operation_cannot_inherit_a_proof_from_samples() {
    let model = r#"
/// Width
input width: Length = 14mm in 12mm..=16mm
fn build() -> Result<Design> {
    let outline = rounded_rectangle(width, height: 10mm, radius: 1mm)?
    let solid = outline.extrude(4mm)?
    require solid.size().x < 20mm
    design(parts: [part("bar", solid)?])
}
"#;
    let folder = Folder::new("range-unsupported", &[("model.fcad", model)]);
    let (exit, report) = check(&folder, &["--all-sizes", "--builds", "4"]);
    assert_eq!(exit, 1, "{report}");
    let region = &regions(&report, "open")[0];
    assert_eq!(region["samples"], 3, "{region}");
    let guard = &region["guards"][0];
    assert_eq!(guard["evidence"], "none");
    assert_eq!(guard["verdict"], "open");
    assert!(
        guard["reason"]
            .as_str()
            .unwrap()
            .contains("rounded_rectangle"),
        "{region}"
    );
}

#[test]
fn subdivision_proves_a_turn_that_the_first_box_cannot_bound() {
    let model = r#"
/// Angle of the plate
input yaw: Angle = 0deg in 0deg..=90deg
fn build() -> Result<Design> {
    let block = box(width: 10mm, depth: 10mm, height: 5mm, center: (0mm, 0mm, 2.5mm))?
    let rotated = block.moved(turn(yaw, around: Z))?
    require (rotated.size().x < 14.6mm)
    design(parts: [part("plate", rotated)?])
}
"#;
    let folder = Folder::new("range-turn-split", &[("model.fcad", model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 0, "{report}");
    let sampled = regions(&report, "sampled");
    assert!(sampled.len() > 4);
    assert_eq!(report["ranges"]["builds"], sampled.len() * 3);
    for region in sampled {
        assert_eq!(region["guards"][0]["evidence"], "proof");
    }
}

#[test]
fn the_smooth_volume_is_not_a_lower_bound_on_printed_facets() {
    let model = r#"
/// Radius
input radius: Length = 2mm in 2mm..=2.0001mm
fn build() -> Result<Design> {
    let peg = cylinder(radius: radius, height: 5mm, at: (0mm, 0mm, 0mm))?
    require peg.volume() > 62.8mm3, "too little material"
    design(parts: [part("peg", peg)?])
}
"#;
    let folder = Folder::new("range-facets", &[("model.fcad", model)]);
    let (exit, report) = check(&folder, &["--all-sizes", "--builds", "1"]);
    assert_eq!(exit, 1, "{report}");
    let region = &regions(&report, "failed")[0];
    assert_eq!(region["guards"][0]["evidence"], "none");
    assert_eq!(
        region["counterexamples"][0]["problems"][0]["reason"],
        "too little material"
    );
}

#[test]
fn a_model_function_cannot_claim_the_interval_rule_of_an_sdk_method() {
    let model = r#"
/// Width
input width: Length = 14mm in 12mm..=16mm
fn volume(s: Solid) -> Volume { s.bounds().size().x * 1mm2 }
fn build() -> Result<Design> {
    let bar = box(width, depth: 10mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    require bar.volume() > 10mm3
    design(parts: [part("bar", bar)?])
}
"#;
    let folder = Folder::new("range-shadow", &[("model.fcad", model)]);
    let (exit, report) = check(&folder, &["--all-sizes", "--builds", "3"]);
    assert_eq!(exit, 1, "{report}");
    let guard = &regions(&report, "open")[0]["guards"][0];
    assert_eq!(guard["evidence"], "none");
    assert!(guard["reason"].as_str().unwrap().contains("bar.volume()"));
}

#[test]
fn a_cut_only_proves_the_outer_span_even_when_every_probe_passes() {
    let model = r#"
/// Width
input width: Length = 14mm in 12mm..=16mm
fn build() -> Result<Design> {
    let bar = box(width, depth: 10mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let end = box(width: 8mm, depth: 12mm, height: 6mm, center: (8mm, 0mm, 2mm))?
    let trimmed = bar.cut(end)?
    require trimmed.size().x < 17mm
    require trimmed.size().x > 9mm
    design(parts: [part("bar", trimmed)?])
}
"#;
    let folder = Folder::new("range-cut", &[("model.fcad", model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    assert!(regions(&report, "failed").is_empty());
    let open = regions(&report, "open");
    assert_eq!(open.len(), 64);
    for region in open {
        assert_eq!(region["samples"], 3, "{region}");
        assert_eq!(region["guards"][0]["evidence"], "proof");
        let minimum = &region["guards"][1];
        assert_eq!(minimum["evidence"], "none");
        assert_eq!(
            minimum["reason"],
            "the interval crosses the comparison limit"
        );
    }
}

fn width_limit(result: &str) -> String {
    format!(
        r#"
/// Width input
input w: Length = 12mm in 10mm..=18mm
fn build() -> Result<Design> {{
    let width = 20mm - (w - 10.7mm).abs()
    let solid = box(width, depth: 10mm, height: 5mm, center: (0mm, 0mm, 2.5mm))?
    let p = part("bar", solid)?
    {result}
}}
"#
    )
}

const FITS: &str = "p.fits_in((19.9mm, 20mm, 20mm))";

#[test]
fn a_direct_requirement_finds_the_interior_width_failure() {
    let model = width_limit(&format!("design(parts: [p], requirements: [{FITS}?])"));
    let folder = Folder::new("direct-limit", &[("model.fcad", &model)]);
    assert_eq!(check(&folder, &["w=10.7mm"]).0, 1);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    let failed = &regions(&report, "failed")[0];
    assert_eq!(failed["guards"][0]["condition"], FITS);
    assert_eq!(failed["evidence"], "none");
}

fn open_requirement(name: &str, model: &str, condition: &str, reason: &str) {
    let folder = Folder::new(name, &[("model.fcad", model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    let region = &regions(&report, "open")[0];
    assert_eq!(region["samples"], 3, "{region}");
    assert_eq!(region["evidence"], "none");
    let guards = region["guards"].as_array().unwrap();
    assert_eq!(guards.len(), 1);
    assert_eq!(guards[0]["condition"], condition);
    assert_eq!(guards[0]["verdict"], "open");
    assert_eq!(guards[0]["reason"], reason);
}

const INDIRECT: &str = "only requirements in a directly returned design are supported";

#[test]
fn a_requirement_in_a_bound_design_stays_open() {
    let model = width_limit(&format!(
        "let d = design(parts: [p], requirements: [{FITS}?])\n    d"
    ));
    open_requirement("bound-design", &model, FITS, INDIRECT);
}

#[test]
fn a_requirement_in_a_conditional_list_stays_open() {
    let model = width_limit(&format!(
        "design(parts: [p], requirements: if w < 12mm {{ [{FITS}?] }} else {{ [] }})"
    ));
    open_requirement("conditional-list", &model, FITS, INDIRECT);
}

#[test]
fn a_conditional_item_does_not_hide_a_limit_or_weaken_a_direct_proof() {
    let model = width_limit(
        "design(parts: [p], requirements: [p.volume_at_most(1100mm3)?,
         if w < 12mm { p.volume_at_least(100mm3)? } else { p.volume_at_least(200mm3)? }])",
    );
    let folder = Folder::new("conditional-item", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &["--all-sizes"]);
    assert_eq!(exit, 1, "{report}");
    let guards = regions(&report, "open")[0]["guards"].as_array().unwrap();
    assert_eq!(guards.len(), 3);
    assert_eq!(guards[0]["condition"], "p.volume_at_most(1100mm3)");
    assert_eq!(guards[0]["verdict"], "proven");
    for (guard, limit) in guards[1..].iter().zip([100, 200]) {
        assert_eq!(guard["condition"], format!("p.volume_at_least({limit}mm3)"));
        assert_eq!(guard["verdict"], "open");
        assert_eq!(guard["reason"], INDIRECT);
    }
}

#[test]
fn a_volume_limit_after_first_layer_relief_stays_open() {
    let model = width_limit("design(parts: [p], requirements: [p.volume_at_most(1100mm3)?])")
        .replace("solid)?", "solid, relief: .By(0.2mm))?");
    open_requirement(
        "relief-volume",
        &model,
        "p.volume_at_most(1100mm3)",
        "volume after first-layer relief is not bounded",
    );
}

#[test]
fn a_volume_limit_on_a_placed_reference_stays_open() {
    let model = width_limit(
        r#"let motor = reference("motor", solid, place: (30mm, 0mm, 0mm))?
    design(parts: [p, motor], requirements: [motor.volume_at_least(100mm3)?])"#,
    );
    open_requirement(
        "reference-volume",
        &model,
        "motor.volume_at_least(100mm3)",
        "volume after reference placement is not bounded",
    );
}

#[test]
fn a_replacement_part_with_the_same_name_cannot_inherit_a_proof() {
    let model = width_limit(
        r#"let other = part("bar", box(width: 8mm, depth: 10mm, height: 5mm, center: (0mm, 0mm, 2.5mm))?)?
    design(parts: [other], requirements: [p.volume_at_most(1100mm3)?])"#,
    );
    open_requirement(
        "replacement-part",
        &model,
        "p.volume_at_most(1100mm3)",
        "cannot identify the same part in the returned design",
    );
}

#[test]
fn a_join_outside_the_bounds_names_the_operation_and_suggests_a_fix() {
    let model = r#"
fn build() -> Result<Design> {
    let base = box(width: 20mm, depth: 10mm, height: 5mm, center: (0mm, 0mm, 2.5mm))?
    let ramp = polygon([(-10.02mm, 0mm), (10.02mm, 0mm), (0.096mm, 0.01mm)])?.extrude(1mm, on: FRONT)?.moved((0mm, 0mm, 5mm))?
    design(parts: [part("bar", base.join(ramp)?)?])
}
"#;
    let folder = Folder::new("ramp-join", &[("model.fcad", model)]);
    let (exit, report) = check(&folder, &[]);
    assert_eq!(exit, 1, "{report}");
    let problem = &report["problems"][0];
    assert_eq!(problem["code"], "unclear");
    assert_eq!(
        problem["message"],
        "join: the facets exceed the bounds on material or position"
    );
    assert_has(problem["hint"].as_str().unwrap(), &["thin features"]);
    let (exit, text) = folder.told(&["explain", "unclear"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(&text, &["join", "cut", "common", "bounds"]);
}

#[test]
fn a_local_requirement_names_the_written_keyword_in_a_type_error() {
    let model = CONTINUOUS.replace("    design(", "    require width\n    design(");
    let folder = Folder::new("require-type", &[("model.fcad", &model)]);
    let (exit, report) = check(&folder, &[]);
    assert_eq!(exit, 1, "{report}");
    let problem = &report["problems"][0];
    assert_eq!(problem["code"], "type_mismatch");
    assert_eq!(
        problem["message"],
        "the value that `require` works on is a Bool, and this is a Length"
    );
}

#[test]
fn a_multiline_requirement_has_one_stable_message_and_one_row() {
    for condition in ["width > 14mm", "width    >\n        14mm"] {
        let model = CONTINUOUS.replace(
            "    design(",
            &format!("    require {condition}\n    design("),
        );
        let folder = Folder::new("require-line", &[("model.fcad", &model)]);
        let (exit, report) = check(&folder, &[]);
        assert_eq!(exit, 1, "{report}");
        assert_eq!(report["problems"][0]["message"], "width > 14mm");
        let (exit, text) = folder.told(&["check", "model.fcad", "--all-sizes", "--builds", "1"]);
        assert_eq!(exit, 1, "{text}");
        assert_has(
            &text,
            &[
                "[refused] width > 14mm\n",
                "Line 6 width > 14mm (open, the interval crosses the comparison limit), evidence none",
            ],
        );
    }
}
