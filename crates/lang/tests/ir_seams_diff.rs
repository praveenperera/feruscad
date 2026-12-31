//! Compare curves, sweeps, tool lists and split parts with fresh evaluations of the source.
use feruscad::{
    BedEdges, BedMargin, Design, Drawing, Exceptions, Joint, Loop, Part, Point2, Point3, PointIn,
    Printer, Subject, Verdict, mm,
};
use feruscad_files::parametric::{
    Check, FitClass, Formula, Key, ParametricModel, Rebuilt, ResolvedJoint, SeamJoint, Status,
};
use feruscad_kernel::{V3, v2, v3};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, Error, lower, lower_with_context, part_key},
    source::Source,
};

const CORNERS: [(f64, f64, f64); 4] = [(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (0., 0., 1.)];

/// An input with a number in its own unit, or a choice with its label
#[derive(Clone, Copy, Debug)]
enum To {
    Size(f64),
    Label(&'static str),
}
use To::{Label, Size};

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

fn complete(source: &Source) -> ParametricModel {
    match lower(source, key("model")).unwrap() {
        Capture::Complete(model) => model,
        Capture::Partial(partial) => panic!("{}: {:#?}", source.name(), partial.omissions()),
    }
}

fn fresh(source: &Source, sizes: &[(String, String)], printer: Printer) -> Design {
    let mut run = capture::run(&Job {
        source,
        sizes,
        printer,
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap();
    match run.take_result() {
        BuildOutcome::Design(design) => design,
        other => panic!("{} {sizes:?}: {other:?}", source.name()),
    }
}

fn edited(model: &ParametricModel, edits: &[(&str, To)]) -> (ParametricModel, Sizes) {
    let mut model = model.clone();
    let mut sizes = vec![];
    for &(name, to) in edits {
        let input = key(name);
        match to {
            Size(value) => {
                let mut amount = model.parameters().value(&input).unwrap();
                amount.value = value;
                sizes.push((name.to_owned(), amount.to_string()));
                let formula = Formula::fixed(amount);
                model = model.with_parameter(&input, formula).unwrap();
            }
            Label(label) => {
                sizes.push((name.to_owned(), label.to_owned()));
                model = model.with_choice(&input, label).unwrap();
            }
        }
    }
    (model, sizes)
}
type Sizes = Vec<(String, String)>;

/// Each edit from the last rebuild, against a full rebuild and a fresh run of the source
fn replay(source: &Source, edits: &[&[(&str, To)]]) -> ParametricModel {
    let model = complete(source);
    let mut last = model.rebuild().unwrap();
    compare(&last, fresh(source, &[], Printer::unmeasured()), &[]);
    for edit in edits {
        let (plan, sizes) = edited(&model, edit);
        let (built, report) = plan.rebuild_from(&last).unwrap();
        assert!(!report.rebuilt_parts.is_empty(), "{sizes:?}");
        compare(&built, fresh(source, &sizes, Printer::unmeasured()), &sizes);
        last = built;
    }
    model
}

fn compare(built: &Rebuilt, design: Design, sizes: &[(String, String)]) {
    assert_eq!(built.parts().len(), design.parts().len());
    let mut requirements = built.model().requirements();
    assert!(requirements.all(|(_, s)| matches!(s, Status::Measured)));
    for part in design.parts() {
        let name = key(part.name().as_str());
        let plan = built.part(&name).unwrap();
        let occurrence = built.placed().iter().find(|p| p.name == name).unwrap();
        for (x, y, z) in CORNERS {
            let p = Point3::new(mm(x), mm(y), mm(z));
            let target = part.to_assembly_frame().apply_point(PointIn::new(p));
            let target: V3 = target.point().into();
            assert!(occurrence.place.point(p.into()).distance_to(target) < 1e-6);
        }
        // each piece of a split part has a bed frame of its own
        if let Some(print) = plan.print.filter(|_| part.seams().is_empty()) {
            // the bed also shifts a part, by the same way for all points
            let bed = part.to_bed_frame().unwrap();
            let mut lift = None;
            for (x, y, z) in CORNERS {
                let p = Point3::new(mm(x), mm(y), mm(z));
                let target = V3::from(bed.apply_point(PointIn::new(p)).point());
                let delta = target - print.point(p.into());
                assert!((delta - *lift.get_or_insert(delta)).len() < 1e-6);
            }
        }
        assert_eq!(plan.body_count(), part.bodies().len());
        for (body, expected) in plan.bodies().zip(part.bodies()) {
            let (a, b) = (body.solid.as_ref(), expected.solid().kernel());
            let (av, bv) = (a.volume_props(), b.volume_props());
            assert!(
                (av.volume - bv.volume).abs() < 1e-7 * bv.volume.max(1.),
                "{name} {sizes:?}: {} vs {}",
                av.volume,
                bv.volume
            );
            assert!(av.center.distance_to(bv.center) < 1e-6);
            let (ab, bb) = (a.bounds(), b.bounds());
            assert!(ab.low.distance_to(bb.low) < 1e-6 && ab.high.distance_to(bb.high) < 1e-6);
            assert!(body.matches_solid(b), "{name} {sizes:?}");
        }
        compare_seams(built, part, &name);
    }
    compare_checks(built, design);
}

fn compare_seams(built: &Rebuilt, part: &Part, name: &Key) {
    let split = built.split(name).unwrap();
    let seams = split.iter().flat_map(|split| &split.seams);
    assert_eq!(seams.clone().count(), part.seams().len(), "{name}");
    for (seam, expected) in seams.zip(part.seams()) {
        // the SDK shows no sketch axes, so a drawing beside the origin tells them
        let sheet = Drawing::from(Loop::rectangle(mm(2.), mm(2.)).unwrap());
        let sheet = sheet.moved(Point2::new(mm(30.), mm(7.))).unwrap();
        let block = sheet.extrude_on(expected.plane(), mm(4.)).unwrap();
        let own = &seam.plane;
        let center = own.to_world(v2(30., 7.)) + own.normal().vector() * 2.;
        let expected_center = block.kernel().volume_props().center;
        assert!(center.distance_to(expected_center) < 1e-9);
        same_joint(&seam.joint, expected.joint());
    }
}

fn same_joint(own: &ResolvedJoint, expected: &Joint) {
    let snug = feruscad::Gap::from(feruscad::Fit::Snug);
    match (own, expected) {
        (SeamJoint::Flat, Joint::Flat) => {}
        (
            &SeamJoint::Pins {
                diameter,
                depth,
                count,
                wall,
                gap,
                upright_holes,
                fixed,
            },
            Joint::Pins(pins),
        ) => {
            assert_eq!(
                [diameter, depth, wall],
                [pins.diameter.in_mm(), pins.depth.in_mm(), pins.wall.in_mm()]
            );
            assert_eq!(count, pins.count as f64);
            assert_eq!([upright_holes, fixed], [pins.upright_holes, pins.fixed]);
            assert_eq!((gap, pins.gap), (FitClass::Snug, snug));
        }
        (
            &SeamJoint::Dovetails {
                slide,
                width,
                depth,
                count,
                wall,
                gap,
            },
            Joint::Dovetails(tails),
        ) => {
            let to = tails.slide;
            assert!((slide.vector() - v3(to.x(), to.y(), to.z())).len() < 1e-12);
            assert_eq!(
                [width, depth, wall],
                [tails.width.in_mm(), tails.depth.in_mm(), tails.wall.in_mm()]
            );
            assert_eq!(count, tails.count as f64);
            assert_eq!((gap, tails.gap), (FitClass::Snug, snug));
        }
        other => panic!("{other:?}"),
    }
}

fn compare_checks(built: &Rebuilt, design: Design) {
    if design.requirements().is_empty() && design.fits().is_empty() {
        return;
    }
    let report = match design.verify(&Exceptions::none()) {
        Ok(ok) => ok.report().clone(),
        Err(err) => err.report,
    };
    let holds = |subject| {
        let answers = report.answers.iter().filter(|a| a.subject == subject);
        let answers: Vec<_> = answers.collect();
        assert!(
            answers
                .iter()
                .all(|a| matches!(a.verdict, Verdict::Holds(_)))
        );
        answers.len()
    };
    let planned = |of: fn(&Check) -> bool| {
        let all = built.model().requirements();
        all.filter(|(own, _)| of(&own.check)).count()
    };
    let clearances = planned(|c| matches!(c, Check::Clearance { .. }));
    let rests = planned(|c| matches!(c, Check::RestsOn { .. }));
    assert_eq!(holds(Subject::Clearance), clearances);
    assert_eq!(holds(Subject::RestsOn), rests);
}

macro_rules! model {
    ($path:literal) => {
        Source::new(
            concat!($path, ".fcad"),
            include_str!(concat!("../../../", $path, ".fcad")),
        )
    };
}

#[test]
fn duct() {
    for source in [model!("models/duct"), model!("examples/duct")] {
        replay(
            &source,
            &[
                &[("collar", Size(20.)), ("turn", Size(60.))],
                &[("hose", Size(50.)), ("wall", Size(2.)), ("bend", Size(80.))],
                &[("fit", Label("Press")), ("height", Size(30.))],
            ],
        );
    }
}

#[test]
fn channel() {
    for source in [model!("models/channel"), model!("examples/channel")] {
        let model = replay(
            &source,
            &[
                &[("tails", Label("true"))],
                &[("radius", Size(700.)), ("turn", Size(80.))],
                &[("radius", Size(200.)), ("turn", Size(20.))],
                &[("tails", Label("true")), ("radius", Size(850.))],
            ],
        );
        let reach = |on| {
            let model = model.with_choice(&key("tails"), on).unwrap();
            let built = model.rebuild().unwrap();
            built.split(&key("channel")).unwrap().unwrap().most_reach
        };
        assert_eq!([reach("false"), reach("true")], [Some(2.5), None]);
    }
}

#[test]
fn bassinet() {
    for source in [model!("models/bassinet"), model!("examples/bassinet")] {
        replay(
            &source,
            &[
                &[("inside_length", Size(200.)), ("rim_width", Size(160.))],
                &[("clearance", Size(0.5)), ("rim_width", Size(190.))],
            ],
        );
    }
}

#[test]
fn calibration() {
    replay(&model!("models/calibration"), &[&[("rod", Size(6.5))]]);
}

#[test]
fn bike_fender() {
    replay(
        &model!("models/ladder/bike-fender"),
        &[&[("wall", Size(2.8))]],
    );
}

#[test]
fn screw_jar() {
    replay(
        &model!("models/ladder/screw-jar"),
        &[&[("turns", Size(1.75))]],
    );
}

fn sample(body: &str) -> Source {
    let text = format!(
        "//! Sample\n/// A size\ninput h: Length = 40mm in 5mm..=400mm\n/// A side\ninput on: Bool = false\n{body}"
    );
    Source::new("sample.fcad", text)
}

fn sample_part(solid: &str) -> Source {
    sample(&format!(
        "fn build() -> Result<Design> {{\n    let own = {solid}\n    design(parts: [part(\"own\", own)?])\n}}"
    ))
}

const TALLER: &[&[(&str, To)]] = &[&[("h", Size(52.))], &[("h", Size(33.))]];

#[test]
fn curved_profiles() {
    let vase = r#"path(from: (0mm, 0mm))?
        .line(to: (20mm, 0mm))?
        .curve(leave: (24mm, 0.14 * h), arrive: (30mm, 0.24 * h), to: (30mm, 0.4 * h))?
        .curve(leave: (30mm, 0.6 * h), arrive: (18mm, 0.7 * h), to: (22mm, h))?
        .line(to: (0mm, h))?
        .close()?"#;
    let ring = r#"path(from: (25mm, 0mm))?
        .line((30mm, 0mm))?
        .arc(through: (33mm, h / 2), to: (30mm, h))?
        .line((27mm, h))?
        .close()?"#;
    let mixed = r#"path(from: (5mm, 0mm))?
        .line(to: (25mm, 0mm))?
        .line(to: (25mm, h / 2))?
        .round(3mm)?
        .curve(leave: (20mm, h / 2 + 4mm), arrive: (15mm, h), to: (10mm, h))?
        .tangent_arc(to: (5mm, h - 4mm))?
        .close()?"#;
    for solid in [
        format!("{vase}.revolve(around: Z, on: FRONT)?"),
        format!("{ring}.revolve(around: Z, on: FRONT)?"),
        format!("{vase}.revolve(around: Z, angle: 200deg, on: FRONT)?"),
        format!("{mixed}.revolve(around: axis(through: (-4mm, 0mm, 0mm), along: Y))?"),
        format!("{mixed}.extrude(h / 4, on: SIDE.moved((h, 0mm, 0mm))?)?"),
        format!(
            "{vase}.revolve(around: Z, on: FRONT)?.shell(open: faces().flat().facing(Z), wall: 2mm)?"
        ),
        format!(
            "{vase}.revolve(around: Z, on: FRONT)?.cut(cylinder(radius: 6mm, height: h, at: (0mm, 0mm, 3mm))?)?"
        ),
    ] {
        replay(&sample_part(&solid), TALLER);
    }
}

/// The turned outlines of the models that an inlay or a texture finishes
#[test]
fn profiles_of_decorated_models() {
    let cases = [
        (
            include_str!("../../../models/vase.fcad"),
            "outside()?.shell(open: faces().flat().facing(Z), wall: thin + relief)?",
            vec![("height", Size(120.)), ("width", Size(70.))],
        ),
        (
            include_str!("../../../models/ladder/picture-vase.fcad"),
            "side(inward: 0mm, low: 0mm, high: high)?.cut(side(inward: wall, low: 3mm, high: high + 1mm)?)?",
            vec![("wall", Size(3.5))],
        ),
    ];
    for (text, solid, edit) in cases {
        // the same functions with a design that stops before the decoration
        let start = text.find("fn build()").unwrap();
        let end = start + text[start..].find("\n}\n").unwrap() + 3;
        let build = format!(
            "fn build() -> Result<Design> {{\n    design(parts: [part(\"own\", {solid})?])\n}}\n"
        );
        let text = format!("{}{build}{}", &text[..start], &text[end..]);
        replay(&Source::new("outline.fcad", text), &[&edit]);
    }
}

#[test]
fn sweeps_and_wires() {
    let path = "joined_wires([wire([(0mm, 0mm, 0mm), (0mm, 0mm, h)])?, wire_arc(from: (0mm, 0mm, h), through: (30mm * (1 - cos(45deg)), 0mm, h + 30mm * sin(45deg)), to: (30mm, 0mm, h + 30mm))?])?";
    let curved = "path(from: (-6mm, -4mm))?.line(to: (6mm, -4mm))?.curve(leave: (9mm, 0mm), arrive: (6mm, 5mm), to: (0mm, 5mm))?.line(to: (-6mm, 5mm))?.close()?";
    for (outlines, rest) in [
        (
            "[drawing_at(0, circle(radius: 5mm)?), drawing_at(1, circle(radius: h / 8)?)]".into(),
            "",
        ),
        (
            "[drawing_at(0, circle(radius: 5mm)?), drawing_at((h / 2 + 3mm) / path.length() + 0.1, circle(radius: 7mm)?), drawing_at(1, circle(radius: 4mm)?)]".into(),
            ", change: .Straight, wall: .Outside(1.5mm)",
        ),
        (
            format!("[drawing_at(0, {curved}), drawing_at(1, {curved})]"),
            ", change: .Smooth(0.1mm), up: Y",
        ),
    ] {
        let source = sample(&format!(
            "fn build() -> Result<Design> {{\n    let path = {path}\n    let own = sweep_between({outlines}, path{rest})?\n    design(parts: [part(\"own\", own)?])\n}}"
        ));
        replay(&source, TALLER);
    }
}

#[test]
fn listed_tools_and_boxes() {
    replay(
        &sample_part(
            "box(width: h, depth: 30mm, height: 10mm, center: (0mm, 0mm, 5mm))?.chamfer(edges().within((-h, -20mm, -0.1mm), (h, 20mm, 0.1mm)), size: h / 40)?.cut_all([cylinder(radius: 3mm, height: 20mm, at: (0mm, 0mm, -5mm))?, cylinder(radius: 2mm, height: 20mm, at: (h / 4, 0mm, -5mm))?])?.join_all([cylinder(radius: 2mm, height: 20mm, at: (-h / 4, 0mm, 1mm))?, cylinder(radius: 1mm, height: 22mm, at: (-h / 4, 8mm, 1mm))?])?",
        ),
        TALLER,
    );
}

#[test]
fn listed_and_shifted_seams() {
    let long = "box(width: 20 * h, depth: 20mm, height: 12mm, center: (0mm, 0mm, 6mm))?";
    let listed = sample(&format!(
        "fn build() -> Result<Design> {{
    let first = seam(plane(at: (-4 * h, 0mm, 0mm), facing: X)?, .Pins(fixed: true))?
    let second = seam(plane(at: (4 * h, 0mm, 0mm), facing: X)?, .Flat)?
    design(parts: [split(\"own\", {long}, [first, second], print: turn(90deg, around: X), most_reach: h / 10)?])
}}"
    ));
    let model = replay(&listed, TALLER);
    let print = model.rebuild().unwrap().parts()[0].print.unwrap();
    assert!(print.point(v3(0., 0., 1.)).distance_to(v3(0., -1., 0.)) < 1e-12);
    let reach = model.parts()[0].manufacturing.most_reach.as_ref().unwrap();
    assert_eq!(model.parameters().value_of(reach).unwrap().value, 4.);
    let shifted = sample(&format!(
        "fn build() -> Result<Design> {{
    let joint: Joint = if on {{ .Pins(diameter: 4mm, fixed: true) }} else {{ .Flat }}
    let pieces = printer.pieces_for(20 * h, joint)?
    let seams = for i in 1..pieces {{ seam(plane(at: (20 * h * (i / pieces) - 10 * h, 0mm, 0mm), facing: X)?, joint)? }}
    design(parts: [split(\"own\", {long}, seams)?])
}}"
    ));
    let edits: &[&[(&str, To)]] = &[
        &[("h", Size(80.))],
        &[("h", Size(12.))],
        &[("h", Size(12.31)), ("on", Label("true"))],
        &[("h", Size(23.7)), ("on", Label("true"))],
    ];
    replay(&shifted, edits);
}

#[test]
fn another_printer() {
    let small = Printer::parse(
        r#"{
          "format": "kit-printer", "version": 1, "name": "small",
          "bed_mm": { "width": 180, "depth": 200, "height": 180 },
          "first_layer": { "height_mm": 0.28 }
        }"#,
    )
    .unwrap();
    let margin = BedMargin::edges(BedEdges {
        left: mm(6.),
        right: mm(2.),
        front: mm(1.),
        back: mm(3.),
    });
    let small = small.with_bed_margin(margin.unwrap()).unwrap();
    for source in [model!("models/channel"), model!("models/calibration")] {
        let context = lower_with_context(&source, key("model"), &small, &|_| unreachable!());
        let model = context.unwrap().into_complete().unwrap();
        compare(
            &model.rebuild().unwrap(),
            fresh(&source, &[], small.clone()),
            &[],
        );
        // the printer of a lowered model can change as well
        let usual = complete(&source);
        let own = model.parameters().printer().unwrap();
        let moved = usual.with_printer(own).unwrap();
        let (built, report) = moved.rebuild_from(&usual.rebuild().unwrap()).unwrap();
        assert!(!report.rebuilt_parts.is_empty());
        compare(&built, fresh(&source, &[], small.clone()), &[]);
    }
}

fn losses(source: &Source) -> String {
    match lower(source, key("model")) {
        Ok(Capture::Complete(_)) => panic!("{} lost nothing", source.text()),
        Ok(Capture::Partial(partial)) => format!("{:?}", partial.omissions()),
        Err(Error::Model(_, notes)) => format!("{notes:?}"),
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn unsupported_options_are_disclosed() {
    let sweep = |rest: &str| {
        sample_part(&format!(
            "sweep_between([drawing_at(0, circle(radius: 5mm)?), drawing_at(1, circle(radius: 4mm)?)], wire([(0mm, 0mm, 0mm), (0mm, 0mm, h)])?{rest})?"
        ))
    };
    replay(&sweep(""), TALLER);
    for rest in [", twist: 90deg", ", size: .Eased(from: 1, to: 2)"] {
        if capture::run(&Job {
            source: &sweep(rest),
            sizes: &[],
            printer: Printer::unmeasured(),
            limits: Default::default(),
            read: &|_| unreachable!(),
        })
        .is_ok()
        {
            assert!(losses(&sweep(rest)).contains("sweep_between"), "{rest}");
        }
    }

    // a fault that turns into another solid is no part of the recipe
    let fallback = sample_part(
        "match box(width: h, depth: 9mm, height: 9mm, center: (0mm, 0mm, 0mm)) {\n        Ok(own) => own\n        Err(_) => sphere(radius: 5mm, center: (0mm, 0mm, 0mm))?\n    }",
    );
    assert!(losses(&fallback).contains("match"));

    let split = |seams: &str, rest: &str| {
        sample(&format!(
            "fn build() -> Result<Design> {{
    let own = box(width: 20 * h, depth: 20mm, height: 12mm, center: (0mm, 0mm, 6mm))?
    let pieces = printer.pieces_for(20 * h, .Flat)?
    let seams = {seams}
    design(parts: [split(\"own\", own, seams{rest})?])
}}"
        ))
    };
    let uneven =
        "for i in 1..pieces { seam(plane(at: (h * i * i, 0mm, 0mm), facing: X)?, .Flat)? }";
    let own_turns = "[seam(plane(at: (0mm, 0mm, 0mm), facing: X)?, .Flat)?]";
    let turned = "[seam(plane(at: (0mm, 0mm, 0mm), facing: X)?.moved(turn(h / 1mm * 1deg, around: Z))?, .Flat)?]";
    let measured = "seams(own, along: X, pieces, .Flat)?";
    for (seams, rest) in [
        (uneven, ""),
        (own_turns, ", prints: [turn(90deg, around: Y)]"),
        (turned, ""),
        (measured, ""),
    ] {
        assert!(losses(&split(seams, rest)).contains("split"), "{seams}");
    }
}

#[test]
fn counts_from_cancelled_sizes_keep_the_rounding() {
    let count = |of: &str| {
        sample_part(&format!(
            "cylinder(radius: 5mm, height: 1mm * ceil(({of} + 3mm - {of}) / STEP), at: (0mm, 0mm, 0mm))?"
        ))
    };
    let far = count("h").text().replace("STEP", "1.3mm");
    replay(&Source::new("sample.fcad", far), &[]);
    // a whole number that a rounding error can pass
    let near = count("h").text().replace("STEP", "1mm");
    losses(&Source::new("sample.fcad", near));
}

#[test]
fn ridges_and_first_layers() {
    for solid in [
        "thread_ridge(radius: 10mm, pitch: h / 13, height: 6mm, inward: true, hand: .Left)?",
        "thread_ridge(radius: h / 4, pitch: 3mm, height: 6mm, depth: 1mm, crest: 0.3mm)?",
        "circle(radius: h / 10)?.extrude(printer.first_layer())?",
    ] {
        replay(&sample_part(solid), TALLER);
    }
}

#[test]
fn a_path_through_driven_points_finds_its_sections_again() {
    let spring = include_str!("../../../models/ladder/spring-button.fcad")
        .replace("14mm - 1.5mm * turns", "stop - 1.5mm * turns");
    let edits: &[&[_]] = &[&[("stop", Size(14.4))], &[("stop", Size(13.8))]];
    replay(&Source::new("spring.fcad", spring), edits);
}
