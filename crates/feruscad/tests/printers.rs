//! What a profile of a printer may say, and which one is refused

use feruscad::{
    Answer, Basis, BedEdges, BedMargin, BlockedArea, Body, Clearance, Color, Design, Direction,
    Drawing, Exceptions, Fault, FaultCode, Filament, Fit, Joint, Length, Limits, Loop, Material,
    Move, Part, PartFit, Point2, Point3, Printer, Seam, Solid, Subject, Verdict, degrees, mm,
};

const SHOP: &str = r#"{"format": "kit-printer", "version": 1, "name": "shop, PLA",
    "bed_mm": {"width": 180, "depth": 170, "height": 160},
    "fits_mm": {"press": -0.05, "snug": 0.05, "sliding": 0.15, "loose": 0.4},
    "hole_allowance_mm": 0.3, "first_layer": {"relief_mm": 0.25, "height_mm": 0.3}}"#;

/// The digests of a cube of 10 mm, for a printer without a profile and for this one
const UNMEASURED: &str = "3458a33fefcb7ddd96a556d1f24185edb6b3aa483691d76503840aaac9369898";
const OF_SHOP: &str = "ad5ddb2ff1a4fbf8960aa247cf1acdd6190c5c12b37966633806ce0301f2b955";

/// A profile with the fields that every one has, and more behind them
fn with(more: &str) -> Result<Printer, Fault> {
    Printer::parse(&format!(
        r#"{{"format": "kit-printer", "version": 1, {more}}}"#
    ))
}

fn said(made: Result<Printer, Fault>) -> String {
    let fault = made.unwrap_err();
    assert_eq!(
        (fault.code, fault.subject.as_str()),
        (FaultCode::BadFile, "printer profile")
    );
    fault.reason.clone()
}

#[test]
fn a_profile_replaces_defaults_and_what_it_leaves_out_stays_marked() {
    let p = Printer::parse(SHOP).unwrap();
    assert_eq!(p.name(), Some("shop, PLA"));
    assert_eq!(
        Fit::ALL.map(|fit| p.gap(fit).in_mm()),
        [-0.05, 0.05, 0.15, 0.4]
    );
    assert_eq!(p.gap(Clearance::new(mm(0.7)).unwrap()), mm(0.7));
    assert_eq!(p.hole(mm(5.0)), mm(5.3));
    let bed = p.bed();
    assert_eq!(
        [bed.width, bed.depth, bed.height],
        [mm(180.0), mm(170.0), mm(160.0)]
    );
    assert_eq!(
        (p.first_layer(), p.first_layer_spread()),
        (mm(0.3), mm(0.25))
    );
    assert_eq!(p.defaults(), [""; 0]);

    let part = with(r#""hole_allowance_mm": 0.1"#).unwrap();
    let plain = Printer::unmeasured();
    assert_eq!(part.gap(Fit::Sliding), plain.gap(Fit::Sliding));
    assert_eq!((part.name(), plain.defaults().len()), (None, 10));
    let mut missing = plain.defaults();
    missing.retain(|name| name != "hole_allowance_mm");
    assert_eq!(part.defaults(), missing);
    // a press fit of zero has no sign
    let tight = with(r#""fits_mm": {"press": -0.0, "snug": 0.1}"#).unwrap();
    assert!(tight.gap(Fit::Press).in_mm().is_sign_positive());
}

#[test]
fn a_broken_profile_is_refused_with_the_place_of_the_fault() {
    let deep = format!("{}1{}", "[".repeat(5000), "]".repeat(5000));
    for (inside, wanted) in [
        (
            r#""fits_mm": {"tight": 0.1}"#,
            r#"it has "fits_mm.tight", which is no part of a printer profile"#,
        ),
        (
            r#""fits_mm": {"snug": 0.25}"#,
            "the gap for sliding, 0.2 mm, is smaller than for snug, 0.25 mm. Give all four fits",
        ),
        (
            r#""fits_mm": {"snug": 0}"#,
            r#""fits_mm.snug" is 0, outside its range from 0.03 to 2 mm"#,
        ),
        (
            r#""hole_allowance_mm": "0.2""#,
            r#""hole_allowance_mm" is not a number"#,
        ),
        (
            r#""bed_mm": {"width": 25.6, "width": 256}"#,
            r#""bed_mm" has "width" twice"#,
        ),
        (r#""bed_mm": 256"#, r#""bed_mm" is not an object in braces"#),
        (
            r#""bed_mm": {"length": 9}"#,
            r#"it has "bed_mm.length", which is no part of a printer profile"#,
        ),
        (
            r#""first_layer": {"height": 9}"#,
            r#"it has "first_layer.height", which is no part of a printer profile"#,
        ),
        (
            r#""nozzle": 0.4"#,
            r#"it has "nozzle", which is no part of a printer profile"#,
        ),
        (r#""name": 7"#, r#"its "name" is not a text"#),
        (r#""name": "  ""#, r#"its "name" has from 1 to 100 bytes"#),
        (r#""version": 1"#, r#"the file has "version" twice"#),
    ] {
        assert_eq!(said(with(inside)), wanted, "{inside}");
    }
    for (whole, wanted) in [
        (
            r#"{"format": "kit-printer", "version": 2}"#,
            "it has another version. This program reads version 1",
        ),
        (
            r#"{"format": "kit-printer", "version": 1.0}"#,
            "it has another version. This program reads version 1",
        ),
        (
            r#"{"format": "kit-printer", "name": "new"}"#,
            r#"it has no "version": 1"#,
        ),
        (r#"{"version": 1}"#, r#"it has no "format": "kit-printer""#),
        (
            r#"{"format": "other"}"#,
            r#"its "format" is not "kit-printer""#,
        ),
        ("[]", "the file is not an object in braces"),
    ] {
        assert_eq!(said(Printer::parse(whole)), wanted, "{whole}");
    }
    for no_json in ["", "{", "{} {}", r#"{"format": "kit-printer",}"#, &deep] {
        assert!(said(Printer::parse(no_json)).starts_with("it is not JSON: "));
    }
}

#[test]
fn every_value_has_its_limits_and_takes_them() {
    let field = |name: &str, x: &str| match name.split_once('.') {
        Some((group, name)) => format!(r#""{group}": {{"{name}": {x}}}"#),
        None => format!(r#""{name}": {x}"#),
    };
    // the values nearest to a limit from both sides, where the other fits leave room
    for (name, good, bad) in [
        ("bed_mm.width", ["20", "5000"], ["19.9", "5000.1"]),
        ("bed_mm.depth", ["20", "5000"], ["19.9", "5000.1"]),
        ("bed_mm.height", ["20", "5000"], ["19.9", "5000.1"]),
        ("fits_mm.press", ["-0.5", "0.1"], ["-0.51", "2.1"]),
        ("fits_mm.snug", ["0.03", "0.2"], ["0.029", "2.1"]),
        ("fits_mm.sliding", ["0.1", "0.3"], ["0.029", "2.1"]),
        ("fits_mm.loose", ["0.2", "2"], ["0.029", "2.01"]),
        ("hole_allowance_mm", ["-1", "2"], ["-1.01", "2.01"]),
        ("first_layer.relief_mm", ["0", "1"], ["-0.01", "1.01"]),
        ("first_layer.height_mm", ["0.05", "1"], ["0.049", "1.01"]),
    ] {
        for x in good {
            let p = with(&field(name, x)).unwrap();
            let values = p.values();
            let found = values.iter().find(|(n, _)| n == name).unwrap().1;
            assert_eq!(found, Length::mm(x.parse().unwrap()), "{name} {x}");
            assert!(!p.defaults().contains(&name.into()));
        }
        for x in bad {
            let wanted = format!("{name:?} is {x}, outside its range from ");
            let found = said(with(&field(name, x)));
            assert!(found.starts_with(&wanted), "{found}");
        }
        for x in ["1e999", "null", "true", "\"1\"", "[1]"] {
            said(with(&field(name, x)));
        }
    }
}

#[test]
fn names_and_files_are_only_so_long() {
    let named = |count| with(&format!(r#""name": "{}""#, "n".repeat(count)));
    assert_eq!(named(100).unwrap().name().unwrap().len(), 100);
    assert_eq!(said(named(101)), r#"its "name" has from 1 to 100 bytes"#);
    let long = |count: usize| {
        let more = count - SHOP.len();
        Printer::parse(&format!("{SHOP}{}", " ".repeat(more)))
    };
    assert_eq!(long(1_000_000).unwrap().hole(mm(1.0)), mm(1.3));
    assert_eq!(said(long(1_000_001)), "it has more than 1000000 bytes");
}

const FULL: &str = r#""bed_margin_mm": {"left": 20, "right": 10, "front": 25, "back": 10},
    "nozzle_mm": 0.6, "max_overhang_deg": 45, "max_bridge_mm": 12.5,
    "material_clearance_bias_mm": {"pla": -0.02, "petg": 0.05, "abs": 0.08, "asa": 0.1}"#;

fn margins(p: &Printer) -> [f64; 4] {
    let m = p.bed_margin();
    [m.left(), m.right(), m.front(), m.back()].map(Length::in_mm)
}

#[test]
fn a_profile_may_have_the_margin_the_nozzle_and_what_the_printer_can_do() {
    let p = with(FULL).unwrap();
    assert_eq!(margins(&p), [20.0, 10.0, 25.0, 10.0]);
    assert_eq!((p.nozzle(), p.max_overhang()), (mm(0.6), degrees(45.0)));
    assert_eq!(p.max_bridge(), Some(mm(12.5)));
    assert_eq!(
        Material::ALL.map(|m| p.material_clearance_bias(m).in_mm()),
        [-0.02, 0.05, 0.08, 0.1]
    );
    assert_eq!(p.left_out(), [""; 0]);
    let names: Vec<String> = p.values().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names.len(), 10 + 4 + 2 + 4);

    // one number is for all edges, and an edge that is not named has no margin
    let all = with(r#""bed_margin_mm": 15"#).unwrap();
    assert_eq!(margins(&all), [15.0; 4]);
    assert_eq!(all.bed_margin(), BedMargin::uniform(mm(15.0)).unwrap());
    let front = with(r#""bed_margin_mm": {"front": 8}"#).unwrap();
    assert_eq!(margins(&front), [0.0, 0.0, 8.0, 0.0]);
    let petg = with(r#""material_clearance_bias_mm": {"petg": 0.05}"#).unwrap();
    assert_eq!(petg.material_clearance_bias(Material::Petg), mm(0.05));
    assert_eq!(petg.material_clearance_bias(Material::Abs), mm(0.0));
    assert!(
        petg.left_out()
            .contains(&"material_clearance_bias_mm.abs".into())
    );
    assert!(
        !petg
            .left_out()
            .contains(&"material_clearance_bias_mm.petg".into())
    );

    // the bed may come after its margin
    let small = r#""bed_margin_mm": 60, "bed_mm": {"width": 121, "depth": 121, "height": 100}"#;
    assert_eq!(margins(&with(small).unwrap()), [60.0; 4]);
}

#[test]
fn an_older_profile_reads_as_before() {
    let p = Printer::parse(SHOP).unwrap();
    assert_eq!(p.values().len(), 10);
    assert_eq!(p.bed_margin(), BedMargin::ZERO);
    assert_eq!((p.nozzle(), p.max_overhang()), (mm(0.4), degrees(50.0)));
    assert_eq!(p.max_bridge(), None);
    assert_eq!(
        p.left_out(),
        [
            "bed_margin_mm.left",
            "bed_margin_mm.right",
            "bed_margin_mm.front",
            "bed_margin_mm.back",
            "nozzle_mm",
            "max_overhang_deg",
            "max_bridge_mm",
            "material_clearance_bias_mm.pla",
            "material_clearance_bias_mm.petg",
            "material_clearance_bias_mm.abs",
            "material_clearance_bias_mm.asa",
        ]
    );
}

fn digest(printer: &Printer) -> String {
    let cube = Solid::block(mm(10.0), mm(10.0), mm(10.0), Point3::ORIGIN).unwrap();
    let parts = vec![Part::new("cube", &cube).unwrap()];
    let design = Design::new(printer, parts, vec![], vec![]).unwrap();
    design.digest().to_string()
}

#[test]
fn the_digest_has_each_new_value_and_stays_the_same_without_them() {
    // made by the version before these values were there
    assert_eq!(digest(&Printer::unmeasured()), UNMEASURED);
    assert_eq!(digest(&Printer::parse(SHOP).unwrap()), OF_SHOP);

    let mut seen = vec![UNMEASURED.to_owned()];
    for more in [
        r#""bed_margin_mm": 15"#,
        r#""bed_margin_mm": {"left": 15}"#,
        r#""bed_margin_mm": {"right": 15}"#,
        r#""nozzle_mm": 0.6"#,
        r#""max_overhang_deg": 45"#,
        r#""max_bridge_mm": 10"#,
        r#""material_clearance_bias_mm": {"petg": 0.05}"#,
        r#""material_clearance_bias_mm": {"abs": 0.05}"#,
        FULL,
    ] {
        let next = digest(&with(more).unwrap());
        assert!(!seen.contains(&next), "{more}");
        seen.push(next);
    }
}

#[test]
fn a_value_that_no_printer_has_is_refused_with_its_range() {
    for (inside, wanted) in [
        (
            r#""bed_margin_mm": -1"#,
            "\"bed_margin_mm\" is -1, outside its range from 0 to",
        ),
        (
            r#""bed_margin_mm": {"left": -0.5}"#,
            "\"bed_margin_mm.left\" is -0.5, outside its range from 0 to",
        ),
        (
            r#""bed_margin_mm": {"top": 5}"#,
            "it has \"bed_margin_mm.top\", which is no part of a printer profile",
        ),
        (r#""bed_margin_mm": "15""#, "\"bed_margin_mm\""),
        (
            r#""bed_margin_mm": 128"#,
            "the margins left and right take 256 mm of a bed that is 256 mm wide, so no part has room",
        ),
        (
            r#""bed_margin_mm": {"front": 200, "back": 60}"#,
            "the margins front and back take 260 mm of a bed that is 256 mm deep, so no part has room",
        ),
        (
            r#""nozzle_mm": 0.05"#,
            "\"nozzle_mm\" is 0.05, outside its range from 0.1 to 2 mm",
        ),
        (
            r#""nozzle_mm": 2.1"#,
            "\"nozzle_mm\" is 2.1, outside its range from 0.1 to 2 mm",
        ),
        (
            r#""max_overhang_deg": 14"#,
            "\"max_overhang_deg\" is 14, outside its range from 15 to 80 degrees",
        ),
        (
            r#""max_overhang_deg": 81"#,
            "\"max_overhang_deg\" is 81, outside its range from 15 to 80 degrees",
        ),
        (
            r#""max_bridge_mm": 201"#,
            "\"max_bridge_mm\" is 201, outside its range from 0 to 200 mm",
        ),
        (
            r#""material_clearance_bias_mm": {"petg": 0.6}"#,
            "\"material_clearance_bias_mm.petg\" is 0.6, outside its range from -0.5 to 0.5 mm",
        ),
        (
            r#""material_clearance_bias_mm": {"nylon": 0.1}"#,
            "it has \"material_clearance_bias_mm.nylon\", which is no part of a printer profile",
        ),
        (
            r#""material_clearance_bias_mm": 0.1"#,
            "\"material_clearance_bias_mm\" is not an object in braces",
        ),
    ] {
        let said = said(with(inside));
        assert!(said.contains(wanted), "{inside}: {said}");
    }
    for good in [
        r#""nozzle_mm": 0.1, "max_overhang_deg": 15, "max_bridge_mm": 0"#,
        r#""nozzle_mm": 2, "max_overhang_deg": 80, "max_bridge_mm": 200"#,
        r#""material_clearance_bias_mm": {"asa": -0.5, "abs": 0.5}"#,
    ] {
        with(good).unwrap();
    }
}

#[test]
fn a_margin_that_leaves_no_room_is_refused_where_it_is_made() {
    for bad in [-0.1, f64::NAN, f64::INFINITY] {
        let refused = BedMargin::uniform(mm(bad)).unwrap_err();
        assert_eq!(refused.code, FaultCode::OutOfRange);
    }
    let edges = |left, right| BedEdges {
        left: mm(left),
        right: mm(right),
        front: mm(0.0),
        back: mm(0.0),
    };
    assert!(BedMargin::edges(edges(5.0, -5.0)).is_err());
    let plain = Printer::unmeasured();
    let half = BedMargin::uniform(mm(128.0)).unwrap();
    let refused = plain.clone().with_bed_margin(half).unwrap_err();
    assert_eq!(
        (refused.code, refused.subject.as_str()),
        (FaultCode::OutOfRange, "bed margin")
    );
    let most = BedMargin::edges(edges(200.0, 55.9)).unwrap();
    let p = plain.with_bed_margin(most).unwrap();
    assert_eq!(p.bed_margin(), most);
}

/// The verdicts of a part on a printer, by the names of the answers
fn answers(p: &Printer, part: Part) -> Vec<Answer> {
    let design = Design::new(p, vec![part], vec![], vec![]).unwrap();
    let report = match design.verify(&Exceptions::none()) {
        Ok(verified) => verified.report().clone(),
        Err(refused) => refused.report.clone(),
    };
    report.answers.iter().cloned().collect()
}

fn answer(p: &Printer, part: &Part, subject: Subject) -> Answer {
    let all = answers(p, part.clone());
    let own = all.into_iter().find(|a| a.subject == subject);
    own.unwrap_or_else(|| panic!("no answer about {subject:?}"))
}

fn is_fine(a: &Answer) -> bool {
    a.verdict.is_holds() && !a.is_warning
}

fn block(size: [f64; 3], low: [f64; 3]) -> Solid {
    let [x, y, z] = [0, 1, 2].map(|i| mm(low[i] + size[i] / 2.0));
    Solid::block(mm(size[0]), mm(size[1]), mm(size[2]), (x, y, z)).unwrap()
}

#[test]
fn a_wide_nozzle_finds_walls_that_a_usual_one_prints() {
    // a wall of 0.8 mm on a wide foot
    let foot = block([20.0, 20.0, 2.0], [0.0; 3]);
    let wall = block([0.8, 20.0, 10.0], [10.0, 0.0, 1.0]);
    let part = Part::new("wall", &foot.join(&wall).unwrap()).unwrap();
    let least = |p: &Printer, part: &Part| {
        let found = answer(p, part, Subject::BodyWidth);
        (is_fine(&found), found.limits)
    };
    let usual = with(r#""nozzle_mm": 0.4"#).unwrap();
    assert_eq!(
        least(&usual, &part).0,
        least(&Printer::unmeasured(), &part).0
    );
    assert!(least(&usual, &part).0);
    let wide = with(r#""nozzle_mm": 0.8"#).unwrap();
    let (is_fine, limits) = least(&wide, &part);
    assert!(!is_fine);
    assert_eq!(limits, Some(Limits::AtLeast(mm(1.0).into())));
    // what a part asks for itself wins
    let own = part.with_least_width(mm(0.8)).unwrap();
    assert!(least(&wide, &own).0);
}

/// A tower whose back leans out by so many degrees from upright
fn leaning(by: f64) -> Part {
    let far = 20.0 * feruscad_trig::sin_cos_degrees(by).0 / feruscad_trig::sin_cos_degrees(by).1;
    let side = [(0.0, 0.0), (30.0, 0.0), (30.0 + far, 20.0), (0.0, 20.0)];
    let side = Loop::polygon(&side.map(|(x, y)| Point2::new(mm(x), mm(y)))).unwrap();
    let solid = Drawing::from(side).extrude(mm(30.0)).unwrap();
    let up = Move::turn(degrees(90.0), Direction::X);
    let solid = solid.moved(up).unwrap();
    Part::new("tower", &solid).unwrap()
}

#[test]
fn a_smaller_overhang_angle_finds_a_slope_that_passed() {
    let part = leaning(45.0);
    let of = |p: &Printer| answer(p, &part, Subject::Overhang);
    assert!(is_fine(&of(&Printer::unmeasured())));
    let strict = with(r#""max_overhang_deg": 35"#).unwrap();
    let found = of(&strict);
    assert!(!is_fine(&found), "{found:?}");
    // a slope of 55 degrees hangs over for a usual printer, and not for one that can do more
    let steep = leaning(55.0);
    assert!(!is_fine(&answer(
        &Printer::unmeasured(),
        &steep,
        Subject::Overhang
    )));
    let able = with(r#""max_overhang_deg": 60"#).unwrap();
    assert!(is_fine(&answer(&able, &steep, Subject::Overhang)));
}

/// Two posts with a slab over the gap between them
fn bridge(gap: f64) -> Part {
    let posts = [0.0, 10.0 + gap].map(|x| block([10.0, 15.0, 12.0], [x, 0.0, 0.0]));
    let slab = block([20.0 + gap, 15.0, 3.0], [0.0, 0.0, 10.0]);
    let all = slab.join(&posts[0]).unwrap().join(&posts[1]).unwrap();
    Part::new("bridge", &all).unwrap()
}

#[test]
fn the_longest_bridge_of_a_printer_decides_which_ones_need_help() {
    let is_good = |p: &Printer, gap| is_fine(&answer(p, &bridge(gap), Subject::Overhang));
    let plain = Printer::unmeasured();
    let short = with(r#""max_bridge_mm": 10"#).unwrap();
    let long = with(r#""max_bridge_mm": 40"#).unwrap();
    assert_eq!(
        [&plain, &short, &long].map(|p| is_good(p, 15.0)),
        [true, false, true]
    );
    assert_eq!(
        [&plain, &short, &long].map(|p| is_good(p, 30.0)),
        [false, false, true]
    );
}

/// The filaments of these tests in the order of their slots
const SPOOLS: [&str; 7] = [
    "PLA",
    "PETG",
    "ABS",
    "Nylon",
    "Grey PETG",
    "ASA black",
    "PLA/PETG blend",
];

fn filament(name: &str) -> Filament {
    let slot = SPOOLS.iter().position(|own| *own == name).unwrap() + 1;
    Filament::new(slot as u32, name, Color::rgb(200, 200, 200)).unwrap()
}

/// A peg in a square hole with this gap on each side, with the filaments of the ring and the peg
fn peg(p: &Printer, gap: f64, filaments: [Option<&str>; 2]) -> Answer {
    let ring = block([30.0, 30.0, 10.0], [-15.0, -15.0, 0.0]);
    let hole = block([10.0, 10.0, 12.0], [-5.0, -5.0, -1.0]);
    let side = 10.0 - 2.0 * gap;
    let inner = block([side, side, 10.0], [-side / 2.0, -side / 2.0, 0.0]);
    let made = |name, solid: &Solid, own: Option<&str>| {
        let part = Part::new(name, solid).unwrap();
        own.map_or(part.clone(), |own| {
            part.with_filament(&filament(own)).unwrap()
        })
    };
    let [of_ring, of_peg] = filaments;
    let parts = vec![
        made("ring", &ring.cut(&hole).unwrap(), of_ring),
        made("peg", &inner, of_peg),
    ];
    let fit = PartFit::clearance(&parts[0], &parts[1], Fit::Sliding).unwrap();
    let design = Design::new(p, parts, vec![fit], vec![]).unwrap();
    let report = match design.verify(&Exceptions::none()) {
        Ok(verified) => verified.report().clone(),
        Err(refused) => refused.report.clone(),
    };
    let mut all = report.answers.iter();
    all.find(|a| a.subject == Subject::Clearance)
        .unwrap()
        .clone()
}

#[test]
fn a_material_changes_the_gap_of_a_class_for_parts_that_print_in_it() {
    let p = with(
        r#""material_clearance_bias_mm": {"petg": 0.05, "abs": 0.1, "asa": 0.12, "pla": -0.04}"#,
    )
    .unwrap();
    for (own, gap) in [
        (None, 0.2),
        (Some("Grey PETG"), 0.25),
        (Some("ABS"), 0.3),
        (Some("ASA black"), 0.32),
        (Some("PLA"), 0.16),
        (Some("Nylon"), 0.2),
    ] {
        assert!(is_fine(&peg(&p, gap, [own; 2])), "{own:?}");
        for off in [-0.04, 0.04] {
            let told = peg(&p, gap + off, [own; 2]);
            assert_eq!(
                told.verdict,
                Verdict::Fails(Basis::Bounded),
                "{own:?} {off}"
            );
        }
        // the model can ask for the same gap
        if let Some(own) = own.map(filament) {
            assert!((p.gap_in(Fit::Sliding, &own) - mm(gap)).abs() < mm(1e-9));
            let exact = Clearance::new(mm(0.7)).unwrap();
            assert_eq!(p.gap_in(exact, &own), mm(0.7));
        }
    }
    let told = peg(&p, 0.2, [Some("PETG"); 2]);
    assert!(
        told.text
            .contains("0.05 mm more than usual for the filament"),
        "{}",
        told.text
    );
    // without a bias the filament changes nothing
    assert!(is_fine(&peg(
        &Printer::unmeasured(),
        0.2,
        [Some("PETG"); 2]
    )));
}

/// A box of 10 mm in two halves that lie this far apart, as the bodies of one part that prints in place
fn halves(gap: f64, filaments: [Option<&str>; 2]) -> Part {
    let half = |name, x: f64, own: Option<&str>| {
        let solid = block([10.0, 10.0, 5.0], [x, 0.0, 0.0]);
        Body::new(name, &solid, own.map(filament).as_ref()).unwrap()
    };
    let [left, right] = filaments;
    let bodies = vec![half("left", 0.0, left), half("right", 10.0 + gap, right)];
    let part = Part::of_bodies("halves", bodies).unwrap();
    part.with_pieces(2).unwrap()
}

#[test]
fn a_round_hole_clearance_hint_accounts_for_material_bias() {
    let printer =
        with(r#""hole_allowance_mm": 0.2, "material_clearance_bias_mm": {"pla": -0.25}"#).unwrap();
    let solid = block([10.0, 10.0, 10.0], [0.0, 0.0, 0.0]);
    let pla = filament("PLA");
    let [a, b] = ["a", "b"].map(|name| {
        Part::new(name, &solid)
            .unwrap()
            .with_filament(&pla)
            .unwrap()
    });
    let fit = PartFit::clearance(&a, &b, Fit::Snug)
        .unwrap()
        .in_round_hole()
        .unwrap();
    let design = |printer: &Printer| {
        Design::new(
            printer,
            vec![a.clone(), b.clone()],
            vec![fit.clone()],
            vec![],
        )
    };
    let fault = design(&printer).unwrap_err();
    assert_eq!(fault.code, FaultCode::NoGap);
    assert_eq!(fault.hints, ["ask for more than 0.17mm"]);
    assert!(design(&printer.with_gap(Fit::Snug, mm(0.171)).unwrap()).is_ok());
}

#[test]
fn a_material_that_needs_less_room_takes_none_from_a_part_of_another_one() {
    let p = with(r#""material_clearance_bias_mm": {"pla": -0.04, "abs": 0.1}"#).unwrap();
    for (other, gap) in [
        (Some("PLA"), 0.16),
        // no bias in the profile, no family that profiles know, and nobody chose one
        (Some("PETG"), 0.2),
        (Some("Nylon"), 0.2),
        (Some("PLA/PETG blend"), 0.2),
        (None, 0.2),
        (Some("ABS"), 0.3),
    ] {
        for both in [[Some("PLA"), other], [other, Some("PLA")]] {
            assert!(is_fine(&peg(&p, gap, both)), "{both:?}");
            assert_eq!(
                peg(&p, gap - 0.04, both).verdict,
                Verdict::Fails(Basis::Bounded),
                "{both:?}"
            );
            // the same holds for bodies of one part
            let told = answer(&p, &halves(0.4, both), Subject::BodyGap);
            let Some(Limits::AtLeast(least)) = told.limits else {
                panic!("{told}")
            };
            assert!((least.value - (gap - 0.02)).abs() < 1e-9, "{both:?}");
        }
    }
}

#[test]
fn a_part_that_prints_in_place_needs_a_gap_that_its_material_leaves() {
    let less =
        |by: f64| with(&format!(r#""material_clearance_bias_mm": {{"pla": {by}}}"#)).unwrap();
    let pla = [Some("PLA"); 2];
    let made = |p: &Printer, part: Part| Design::new(p, vec![part], vec![], vec![]);
    // nothing of the gap is left, or no more than what facets take of it
    for by in [-0.5, -0.25, -0.2, -0.18] {
        let fault = made(&less(by), halves(0.001, pla)).unwrap_err();
        assert_eq!(fault.code, FaultCode::NoGap, "{by}: {fault}");
        assert_eq!(fault.subject, "part halves, body gap", "{by}: {fault}");
        assert!(!fault.reason.contains("hole"), "{by}: {fault}");
    }
    let tight = halves(0.1, pla).with_body_gap(Fit::Snug).unwrap();
    assert_eq!(made(&less(-0.1), tight).unwrap_err().code, FaultCode::NoGap);

    // a smaller one is what the check asks for
    let told = answer(&less(-0.17), &halves(0.001, pla), Subject::BodyGap);
    assert_eq!(told.verdict, Verdict::Fails(Basis::Bounded));
    assert!(is_fine(&answer(
        &less(-0.17),
        &halves(0.03, pla),
        Subject::BodyGap
    )));

    // it says nothing about a length, about another material, and about a part in one piece
    let exact = Clearance::new(mm(0.2)).unwrap();
    let far = less(-0.25);
    for part in [
        halves(0.2, pla).with_body_gap(exact).unwrap(),
        halves(0.2, [Some("PLA"), Some("Nylon")]),
        halves(0.2, [None; 2]),
        halves(0.2, pla).with_pieces(1).unwrap(),
    ] {
        made(&far, part).unwrap();
    }
}

#[test]
fn the_pieces_of_a_split_part_need_a_gap_that_their_material_leaves() {
    let p = with(r#""material_clearance_bias_mm": {"pla": -0.25}"#).unwrap();
    let bar = block([60.0, 10.0, 10.0], [0.0, 0.0, 0.0]);
    let seams = Seam::evenly(&bar, Direction::X, 2, Joint::Flat).unwrap();
    let part = Part::split("bar", &bar, seams).unwrap();
    let part = part.with_filament(&filament("PLA")).unwrap();
    let made = |part: Part| Design::new(&p, vec![part], vec![], vec![]);
    made(part.clone()).unwrap();
    let fault = made(part.with_pieces(2).unwrap()).unwrap_err();
    assert_eq!(fault.code, FaultCode::NoGap, "{fault}");
}

#[test]
fn sources_follow_optional_settings_and_change_the_digest() {
    let profile = with(
        r#""bed_margin_mm":{"left":{"value":5,"source":"measured"}},
        "nozzle_mm":{"value":0.4,"source":"manufacturer_spec"},
        "max_overhang_deg":{"value":45,"source":"estimate"},
        "max_bridge_mm":{"value":12,"source":"measured"},
        "material_clearance_bias_mm":{"petg":{"value":0.02,"source":"measured_variation"}}"#,
    )
    .unwrap();
    let settings = profile.settings();
    let source = |name| {
        settings
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .source
            .as_str()
    };
    assert_eq!(source("bed_margin_mm.left"), "measured");
    assert_eq!(source("bed_margin_mm.right"), "default");
    assert_eq!(source("nozzle_mm"), "manufacturer_spec");
    assert_eq!(source("max_overhang_deg"), "estimate");
    assert_eq!(source("max_bridge_mm"), "measured");
    assert_eq!(
        source("material_clearance_bias_mm.petg"),
        "measured_variation"
    );
    let overridden = profile.clone().with_nozzle(mm(0.4)).unwrap();
    assert_ne!(digest(&profile), digest(&overridden));
    for bad in [
        r#"{"value":0.2}"#,
        r#"{"source":"measured"}"#,
        r#"{"source":"design","value":0.2}"#,
        r#"{"source":"measured","value":9}"#,
        r#"{"source":"measured","source":"default","value":0.2}"#,
        r#"{"source":"measured","value":0.2,"from":"measured"}"#,
    ] {
        assert_eq!(
            with(&format!(r#""hole_allowance_mm":{bad}"#))
                .unwrap_err()
                .code,
            FaultCode::BadFile
        );
    }
}

/// The digest of the cube in v0.1.0 for a printer with 5 mm along the left edge
const PLAIN_LEFT: &str = "ba91c2f82e60fd6147ad5817f59e19395be6e3eadf6e9b444025489e6fa2d74d";

#[test]
fn plain_margins_of_some_edges_keep_their_digest() {
    // made by v0.1.0, which had no sources
    for (margin, wanted) in [
        (
            "{}",
            "c2a95cd4e4a3c7551cd7112e0610b26da5db684ff89677d6d67220f34d10db4c",
        ),
        (r#"{"left":5}"#, PLAIN_LEFT),
        (r#"{"left":5,"right":0,"front":0,"back":0}"#, PLAIN_LEFT),
        (
            "5",
            "e0798d72f5ca33bcb691603cd5ed008a889b40f8a247cfce1f21f8c60d2f72c5",
        ),
    ] {
        let found = digest(&with(&format!(r#""bed_margin_mm":{margin}"#)).unwrap());
        assert_eq!(found, wanted, "{margin}");
    }
}

#[test]
fn a_source_that_a_margin_names_changes_its_digest() {
    let mut seen = vec![PLAIN_LEFT.to_owned()];
    for margin in [
        r#"{"left":{"value":5,"source":"measured"}}"#,
        r#"{"left":{"value":5,"source":"default"}}"#,
        r#"{"left":5,"right":{"value":0,"source":"measured"}}"#,
        // naming the default is not the same as leaving the edge out
        r#"{"left":5,"right":{"value":0,"source":"default"}}"#,
    ] {
        let next = digest(&with(&format!(r#""bed_margin_mm":{margin}"#)).unwrap());
        assert!(!seen.contains(&next), "{margin}");
        seen.push(next);
    }
    // a plain number is an estimate, so saying so changes nothing
    let said = with(r#""bed_margin_mm":{"left":{"value":5,"source":"estimate"}}"#).unwrap();
    assert_eq!(digest(&said), PLAIN_LEFT);
    // the report still tells the edge that somebody gave from the others
    let plain = with(r#""bed_margin_mm":{"left":5}"#).unwrap();
    let sources = plain.settings().into_iter();
    let sources: Vec<_> = sources
        .filter(|own| own.name.starts_with("bed_margin_mm."))
        .map(|own| own.source.as_str())
        .collect();
    assert_eq!(sources, ["estimate", "default", "default", "default"]);
}

const CORNER: &str =
    r#""bed_exclude_areas_mm": [{"min_x": 0, "max_x": 18, "min_y": 0, "max_y": 28}]"#;

fn corner() -> BlockedArea {
    BlockedArea::new([mm(0.0), mm(18.0)], [mm(0.0), mm(28.0)]).unwrap()
}

#[test]
fn a_profile_may_block_areas_of_the_bed() {
    let p = with(CORNER).unwrap();
    assert!(p.blocked_areas().eq([corner()]));
    let own = Printer::unmeasured()
        .with_blocked_areas([corner()])
        .unwrap();
    assert_eq!(p, own);
    let two = with(
        r#""bed_exclude_areas_mm": [
            {"min_x": 0, "max_x": 18, "min_y": 0, "max_y": 28, "source": "manufacturer_spec"},
            {"source": "measured", "max_y": 256, "min_y": 250.5, "max_x": 256, "min_x": 200}
        ]"#,
    )
    .unwrap();
    let settings = two.settings();
    let blocked: Vec<_> = settings
        .iter()
        .filter(|own| own.name.starts_with("bed_exclude_areas_mm."))
        .map(|own| (own.name.as_str(), own.value.value, own.source.as_str()))
        .collect();
    assert_eq!(
        blocked,
        [
            ("bed_exclude_areas_mm.0.min_x", 0.0, "manufacturer_spec"),
            ("bed_exclude_areas_mm.0.max_x", 18.0, "manufacturer_spec"),
            ("bed_exclude_areas_mm.0.min_y", 0.0, "manufacturer_spec"),
            ("bed_exclude_areas_mm.0.max_y", 28.0, "manufacturer_spec"),
            ("bed_exclude_areas_mm.1.min_x", 200.0, "measured"),
            ("bed_exclude_areas_mm.1.max_x", 256.0, "measured"),
            ("bed_exclude_areas_mm.1.min_y", 250.5, "measured"),
            ("bed_exclude_areas_mm.1.max_y", 256.0, "measured"),
        ]
    );
    // the bed may come after them
    let large = r#""bed_exclude_areas_mm": [{"min_x": 290, "max_x": 300, "min_y": 0, "max_y": 9}],
        "bed_mm": {"width": 300, "depth": 300, "height": 300}"#;
    with(large).unwrap();
}

#[test]
fn blocked_areas_change_the_digest_and_none_leave_it() {
    let empty = with(r#""bed_exclude_areas_mm": []"#).unwrap();
    assert_eq!(digest(&empty), UNMEASURED);
    assert_eq!(empty.settings(), Printer::unmeasured().settings());
    let said = |source: &str| CORNER.replace('}', &format!(r#", "source": "{source}"}}"#));
    let mut seen = vec![UNMEASURED.to_owned()];
    for more in [
        CORNER.to_owned(),
        CORNER.replace("18", "19"),
        said("measured"),
        said("default"),
    ] {
        let next = digest(&with(&more).unwrap());
        assert!(!seen.contains(&next), "{more}");
        seen.push(next);
    }
    // plain numbers are an estimate, so saying so changes nothing
    assert_eq!(digest(&with(&said("estimate")).unwrap()), seen[1]);
}

#[test]
fn a_blocked_area_that_no_bed_has_is_refused() {
    let area = |x: [f64; 2], y: [f64; 2]| {
        format!(
            r#""bed_exclude_areas_mm": [{{"min_x": {}, "max_x": {}, "min_y": {}, "max_y": {}}}]"#,
            x[0], x[1], y[0], y[1]
        )
    };
    let many = vec![r#"{"min_x": 0, "max_x": 1, "min_y": 0, "max_y": 1}"#; 33].join(",");
    for (more, wanted) in [
        (
            area([18.0, 0.0], [0.0, 28.0]),
            "\"bed_exclude_areas_mm.0\": its x goes from 18 mm to 0 mm, and the second has to be larger",
        ),
        (
            area([0.0, 18.0], [28.0, 28.0]),
            "its y goes from 28 mm to 28 mm",
        ),
        (
            area([-1.0, 18.0], [0.0, 28.0]),
            "\"bed_exclude_areas_mm.0.min_x\" is -1, outside its range from 0 to",
        ),
        (
            area([0.0, 257.0], [0.0, 28.0]),
            "\"bed_exclude_areas_mm\": its x ends at 257 mm, on a bed that is 256 mm wide",
        ),
        (
            area([0.0, 18.0], [0.0, 256.5]),
            "its y ends at 256.5 mm, on a bed that is 256 mm deep",
        ),
        (
            area([0.0, 256.0], [0.0, 256.0]),
            "the bed has no room left beside its blocked areas and its margins",
        ),
        (
            format!(
                "{}, \"bed_margin_mm\": 50",
                area([50.0, 206.0], [50.0, 206.0])
            ),
            "the bed has no room left",
        ),
        (
            // two of them that take the bed together
            r#""bed_exclude_areas_mm": [
                {"min_x": 0, "max_x": 100, "min_y": 0, "max_y": 256},
                {"min_x": 90, "max_x": 256, "min_y": 0, "max_y": 256}]"#
                .into(),
            "the bed has no room left",
        ),
        (
            format!(r#""bed_exclude_areas_mm": [{many}]"#),
            "there are 33 of them, and a printer has up to 32",
        ),
        (
            r#""bed_exclude_areas_mm": {"min_x": 0}"#.into(),
            "\"bed_exclude_areas_mm\" is not a list in brackets",
        ),
        (
            r#""bed_exclude_areas_mm": ["0x0"]"#.into(),
            "\"bed_exclude_areas_mm.0\" is not an object in braces",
        ),
        (
            CORNER.replace(r#", "max_y": 28"#, ""),
            "\"bed_exclude_areas_mm.0\" has no \"max_y\"",
        ),
        (
            CORNER.replace("max_y", "back"),
            "it has \"bed_exclude_areas_mm.0.back\", which is no part of a printer profile",
        ),
        (
            CORNER.replace("28", "28, \"source\": \"guess\""),
            "\"bed_exclude_areas_mm.0\" has an unknown source",
        ),
    ] {
        let said = said(with(&more));
        assert!(said.contains(wanted), "{more}: {said}");
    }
}

#[test]
fn a_bed_and_a_margin_have_to_go_with_the_blocked_areas() {
    let p = Printer::unmeasured()
        .with_blocked_areas([corner()])
        .unwrap();
    let small = feruscad::Bed {
        width: mm(200.0),
        depth: mm(27.0),
        height: mm(200.0),
    };
    let refused = p.clone().with_bed(small).unwrap_err();
    assert_eq!(
        (refused.code, refused.subject.as_str()),
        (FaultCode::OutOfRange, "blocked bed area")
    );
    // only the corner is left inside of these margins
    let margin = BedMargin::edges(BedEdges {
        left: mm(0.0),
        right: mm(238.0),
        front: mm(0.0),
        back: mm(228.0),
    });
    assert!(p.with_bed_margin(margin.unwrap()).is_err());
    for bad in [f64::NAN, f64::INFINITY, -1.0] {
        assert!(BlockedArea::new([mm(bad), mm(5.0)], [mm(0.0), mm(5.0)]).is_err());
        assert!(BlockedArea::new([mm(0.0), mm(5.0)], [mm(0.0), mm(bad)]).is_err());
    }
}

#[test]
fn a_long_part_is_split_for_the_room_beside_the_blocked_areas() {
    let pieces = |p: &Printer, length: f64| p.pieces_for(mm(length), &Joint::Flat).unwrap();
    // beside a corner, a long piece still has the whole bed
    let cut = Printer::unmeasured()
        .with_blocked_areas([corner()])
        .unwrap();
    assert_eq!(pieces(&cut, 246.0), 1);
    // a strip across the bed takes from its depth
    let strip = BlockedArea::new([mm(0.0), mm(256.0)], [mm(0.0), mm(20.0)]).unwrap();
    let front = Printer::unmeasured().with_blocked_areas([strip]).unwrap();
    assert_eq!(pieces(&front, 226.0), 1);
    assert_eq!(pieces(&front, 227.0), 2);
}
