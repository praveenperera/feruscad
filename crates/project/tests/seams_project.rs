//! Curves, sweeps, tool lists and seams in `.fcadproj` files, and files that no model fits.
#[path = "project/zipped.rs"]
mod zipped;

use feruscad_files::parametric::{Formula, Key, ParametricModel, Rebuilt};
use feruscad_lang::{
    parametric::{Capture, lower},
    source::Source,
};
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};
use serde_json::{Value, json};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn lowered(name: &str, text: &str) -> ParametricModel {
    match lower(&Source::new(name, text), key("model")).unwrap() {
        Capture::Complete(model) => model,
        Capture::Partial(partial) => panic!("{name}: {:?}", partial.omissions()),
    }
}

fn saved(model: ParametricModel) -> Vec<u8> {
    let file: FileName = "model.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(file.clone(), [(file, vec![])]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    save_project_bytes(&project).unwrap().bytes
}

fn same_geometry(a: &Rebuilt, b: &Rebuilt) {
    assert_eq!(a.parts().len(), b.parts().len());
    for (left, right) in a.parts().iter().zip(b.parts()) {
        assert_eq!((&left.name, left.print), (&right.name, right.print));
        let own = &left.single_body().unwrap().solid;
        let other = &right.single_body().unwrap().solid;
        assert_eq!(own.bounds(), other.bounds());
        assert_eq!(own.volume(), other.volume());
        assert_eq!(a.split(&left.name), b.split(&right.name));
    }
}

/// Save, open and save again, then rebuild and edit both sides
fn round_trip(model: &ParametricModel, edit: Option<(&str, f64)>) {
    let bytes = saved(model.clone());
    let opened = open_project_bytes(&bytes).unwrap();
    assert!(opened.report.is_clean());
    let own = opened.project.model();
    assert_eq!(own.parts(), model.parts());
    assert_eq!(own.parameters().printer(), model.parameters().printer());
    assert!(save_project_bytes(&opened.project).unwrap().bytes == bytes);
    let built = own.rebuild().unwrap();
    same_geometry(&built, &model.rebuild().unwrap());
    if let Some((name, value)) = edit {
        let mut amount = model.parameters().value(&key(name)).unwrap();
        amount.value = value;
        let changed = |model: &ParametricModel| {
            let formula = Formula::fixed(amount);
            model.with_parameter(&key(name), formula).unwrap()
        };
        let (some, report) = changed(own).rebuild_from(&built).unwrap();
        assert!(!report.rebuilt_parts.is_empty());
        same_geometry(&some, &changed(model).rebuild().unwrap());
    }
}

#[test]
fn seated_walls_follow_edits_after_reopening() {
    use feruscad_files::parametric::Status;
    let source = r#"let wide = 4mm
fn build() -> Result<Design> {
    let cup = part("cup", box(width: 12mm, depth: 12mm, height: 10mm, center: (0mm, 0mm, 5mm))?
        .cut(box(width: 4mm, depth: 4mm, height: 10mm, center: (0mm, 0mm, 7mm))?)?)?
    let peg = part("peg", box(width: wide, depth: wide, height: 12mm, center: (0mm, 0mm, 8mm))?)?
    design(parts: [cup, peg], fits: [line_to_line(cup, peg, around: Z)?])
}"#;
    let compensated = source.replace("around: Z", "round_hole: true");
    let model = lowered("hole.fcad", &compensated);
    let opened = open_project_bytes(&saved(model)).unwrap();
    let model = opened.project.model();
    let mut printer = model.printer().unwrap();
    printer.hole_compensation = 0.;
    assert!(
        model
            .rebuild()
            .unwrap()
            .model()
            .requirements()
            .any(|(_, s)| matches!(s, Status::Failed { .. }))
    );
    assert!(
        model
            .with_printer(printer)
            .unwrap()
            .rebuild()
            .unwrap()
            .model()
            .requirements()
            .any(|(_, s)| matches!(s, Status::Measured))
    );
    for axis in ["around: Z", "along: X"] {
        let model = lowered("seat.fcad", &source.replace("around: Z", axis));
        let opened = open_project_bytes(&saved(model)).unwrap();
        assert!(opened.report.is_clean());
        let model = opened.project.model();
        let built = model.rebuild().unwrap();
        assert!(
            built
                .model()
                .requirements()
                .any(|(_, s)| matches!(s, Status::Measured))
        );
        let changed = model
            .with_parameter(&key("wide"), Formula::mm(3.6))
            .unwrap();
        let (edited, _) = changed.rebuild_from(&built).unwrap();
        assert!(
            edited
                .model()
                .requirements()
                .any(|(_, s)| matches!(s,Status::Failed{reason,..} if reason.contains("side gap")))
        );
    }
}

#[test]
fn numbered_and_body_selectors_survive_reopening() {
    use feruscad_files::parametric::Status;
    let source = r#"fn build() -> Result<Design> {
    let whole = box(width: 100mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let beam = split("beam", whole, seams: [seam(plane(at: (0mm, 0mm, 0mm), facing: X)?, .Pins())?])?
    let clip = part("clip", box(width: 10mm, depth: 10mm, height: 10mm, center: (25mm, 0mm, 15mm))?)?
    design(parts: [beam, clip], fits: [FIT])
}"#;
    let tails = source
        .replace(".Pins()", ".Dovetails(slide: Z, width: 6mm, count: 1)")
        .replace("FIT", "line_to_line(beam.piece(2)?, clip)?");
    let captured = lower(&Source::new("tails.fcad", tails), key("model")).unwrap();
    let Capture::Partial(partial) = captured else {
        panic!("dovetail piece checks must report a capture loss");
    };
    assert!(!partial.omissions().is_empty());
    let replay = partial.into_partial_model().rebuild().unwrap();
    assert!(
        replay
            .model()
            .requirements()
            .all(|(_, s)| !matches!(s, Status::Failed { .. }))
    );

    let fit = "line_to_line(beam.piece(1)?, beam.pin(1)?, within: 0.12mm)";
    let petg = source.replace("FIT", &format!("{fit}?")).replace(
        "seams: [",
        r#"filament: filament(1, "PETG", rgb(1, 2, 3))?, seams: ["#,
    );
    let Capture::Partial(partial) = lower(&Source::new("petg.fcad", petg), key("model")).unwrap()
    else {
        panic!("the joint gap depends on the filament");
    };
    assert!(
        partial
            .omissions()
            .iter()
            .any(|loss| loss.why.contains(fit)),
        "{:?}",
        partial.omissions()
    );
    let rebuilt = partial.into_partial_model().rebuild().unwrap();
    assert_eq!(
        rebuilt.model().requirements().next().unwrap().1,
        &Status::Unchecked
    );

    for (fit, holds) in [
        (
            "line_to_line(beam.piece(2)?, clip.body_at((25mm, 0mm, 15mm))?)?",
            true,
        ),
        ("line_to_line(beam.piece(1)?, clip)?", false),
        (
            "line_to_line(beam.piece(1)?, beam.pin(1)?, within: 0.15mm)?",
            true,
        ),
    ] {
        let model = lowered("beam.fcad", &source.replace("FIT", fit));
        let opened = open_project_bytes(&saved(model)).unwrap();
        assert!(opened.report.is_clean());
        let model = opened.project.model();
        let rebuilt = model.rebuild().unwrap();
        if fit.contains(".pin(") {
            let mut printer = model.printer().unwrap();
            assert_eq!(printer.snug, 0.1);
            printer.sliding = 0.3;
            printer.snug = 0.3;
            let changed = model.with_printer(printer).unwrap();
            let (edited, report) = changed.rebuild_from(&rebuilt).unwrap();
            assert!(!report.rechecked_requirements.is_empty());
            let full = changed.rebuild().unwrap();
            assert!(
                edited
                    .model()
                    .requirements()
                    .eq(full.model().requirements())
            );
            assert!(
                edited
                    .model()
                    .requirements()
                    .any(|(_, s)| matches!(s, Status::Failed { .. }))
            );
        }
        let checks = rebuilt.model().requirements().collect::<Vec<_>>();
        assert!(!checks.is_empty());
        assert_eq!(
            checks.iter().all(|(_, s)| matches!(s, Status::Measured)),
            holds,
            "{fit}: {checks:?}"
        );
    }
}

macro_rules! model {
    ($path:literal, $edit:expr) => {
        round_trip(
            &lowered($path, include_str!(concat!("../../../models/", $path))),
            $edit,
        )
    };
}

#[test]
fn duct() {
    model!("duct.fcad", Some(("collar", 20.)));
}

#[test]
fn channel() {
    model!("channel.fcad", Some(("radius", 700.)));
    let text = include_str!("../../../models/channel.fcad");
    let tails = lowered("channel.fcad", text).with_choice(&key("tails"), "true");
    round_trip(&tails.unwrap(), None);
}

#[test]
fn bassinet() {
    model!("bassinet.fcad", Some(("rim_width", 160.)));
}

#[test]
fn calibration() {
    model!("calibration.fcad", Some(("rod", 6.)));
}

#[test]
fn bike_fender() {
    model!("ladder/bike-fender.fcad", Some(("wall", 2.8)));
}

#[test]
fn screw_jar() {
    model!("ladder/screw-jar.fcad", Some(("turns", 1.75)));
}

const VASE: &str = r#"//! Vase
/// Height
input h: Length = 60mm in 40mm..=90mm
fn build() -> Result<Design> {
    let vase = path(from: (0mm, 0mm))?
        .line(to: (20mm, 0mm))?
        .line(to: (20mm, 6mm))?
        .round(2mm)?
        .curve(leave: (24mm, 0.14 * h), arrive: (30mm, 0.24 * h), to: (30mm, 0.4 * h))?
        .arc(through: (31mm, 0.5 * h), to: (30mm, 0.6 * h))?
        .tangent_arc(to: (22mm, h))?
        .line(to: (0mm, h))?
        .close()?
        .revolve(around: Z, on: FRONT)?
    design(parts: [part("vase", vase)?])
}"#;

const LISTED: &str = r#"//! Bar
/// Width
input h: Length = 40mm in 20mm..=90mm
fn build() -> Result<Design> {
    let bar = box(width: 10 * h, depth: 20mm, height: 12mm, center: (0mm, 0mm, 6mm))?
    let first = seam(plane(at: (-2 * h, 0mm, 0mm), facing: X)?, .Pins(fixed: true))?
    let second = seam(plane(at: (2 * h, 0mm, 0mm), facing: X)?, .Dovetails(slide: Z, gap: .Loose))?
    design(parts: [split("bar", bar, [first, second])?])
}"#;

#[test]
fn curved_profiles_and_listed_seams() {
    round_trip(&lowered("vase.fcad", VASE), Some(("h", 72.)));
    round_trip(&lowered("bar.fcad", LISTED), Some(("h", 50.)));
}

/// Every value with this field name, from the outside in
fn found<'a>(json: &'a mut Value, name: &str) -> Option<&'a mut Value> {
    match json {
        Value::Object(fields) => {
            if fields.contains_key(name) {
                return fields.get_mut(name);
            }
            fields.values_mut().find_map(|value| found(value, name))
        }
        Value::Array(items) => items.iter_mut().find_map(|value| found(value, name)),
        _ => None,
    }
}

/// The value at the end of a path of field names, each inside of the one before
fn at<'a>(json: &'a mut Value, path: &str) -> &'a mut Value {
    path.split('/').fold(json, |own, name| {
        found(own, name).unwrap_or_else(|| panic!("no {name} of {path}"))
    })
}

fn refuses(bytes: &[u8], what: &str, why: &str, change: impl FnOnce(&mut Value)) {
    let mut files = zipped::unzipped(bytes);
    let mut json: Value = serde_json::from_slice(&files["model.json"]).unwrap();
    let before = json.clone();
    change(&mut json);
    assert_ne!(json, before, "{what}");
    files.insert("model.json".into(), serde_json::to_vec(&json).unwrap());
    zipped::relist(&mut files, "model.json");
    let opened = open_project_bytes(&zipped::zipped(&files));
    let told = opened.expect_err(what).to_string();
    assert!(told.contains(why), "{what}: {told}");
}

#[test]
fn malformed_recipes_fail_during_load() {
    let vase = saved(lowered("vase.fcad", VASE));
    let bar = saved(lowered("bar.fcad", LISTED));
    let duct = saved(lowered(
        "duct.fcad",
        include_str!("../../../models/duct.fcad"),
    ));
    let channel = saved(lowered(
        "channel.fcad",
        include_str!("../../../models/channel.fcad"),
    ));
    let basket = saved(lowered(
        "bassinet.fcad",
        include_str!("../../../models/bassinet.fcad"),
    ));
    let cases: Vec<(&[u8], &str, Value)> = vec![
        (&vase, "strokes", json!([])),
        (&duct, "path", json!([])),
        (&bar, "split", json!([])),
    ];
    for (bytes, path, wrong) in cases {
        refuses(bytes, path, "invalid length 0", |json| {
            *at(json, path) = wrong
        });
    }
    let cases: Vec<(&[u8], &str, Value, &str)> = vec![
        (
            &vase,
            "strokes/strokes",
            json!([]),
            "at least one stroke after its start",
        ),
        (
            &vase,
            "strokes/strokes",
            json!([{"spiral": 3}]),
            "unknown variant `spiral`",
        ),
        (
            &vase,
            "arc/through",
            json!([]),
            "expected an array of length 2",
        ),
        (&vase, "start", json!(["1 mm"]), "expected a sequence"),
        (
            &duct,
            "stations",
            json!([]),
            "a sweep between outlines needs two of them",
        ),
        (&duct, "path/pieces", json!([]), "a wire needs a curve"),
        (
            &duct,
            "path/pieces",
            json!([{"lines": {"points": []}}]),
            "a wire needs a curve",
        ),
        (&duct, "change", json!("wobbly"), "unknown variant `wobbly`"),
        (
            &duct,
            "wall",
            json!({"inside": {"wall": null}}),
            "expected a sequence",
        ),
        (&basket, "rows", json!([]), "need the same rectangular grid"),
        (&basket, "degree_along", json!(0), "a degree from 1 to 9"),
        (&basket, "degree_up", Value::Null, "expected usize"),
        (
            &basket,
            "tools",
            json!([]),
            "a set operation needs at least one tool",
        ),
        (&bar, "listed", json!([]), "a split part has 1 to 20 seams"),
        (
            &bar,
            "options",
            json!([]),
            "a choice between joints needs at least one option",
        ),
        (
            &bar,
            "options",
            json!([{"glue": {}}]),
            "unknown variant `glue`",
        ),
        (
            &channel,
            "split/options",
            json!([]),
            "a choice between joints needs at least one option",
        ),
        (
            &channel,
            "bed_room",
            Value::Null,
            "the count of pieces needs the bed",
        ),
        (&channel, "bed_room", json!(-3), "invalid calibration"),
        (
            &channel,
            "split/angles",
            json!([]),
            "expected an array of length 2",
        ),
        (&channel, "split/pieces", Value::Null, "expected a sequence"),
    ];
    for (bytes, path, wrong, why) in cases {
        let what = format!("{path}: {wrong}");
        refuses(bytes, &what, why, |json| *at(json, path) = wrong);
    }
    let mut files = zipped::unzipped(&vase);
    zipped::swap(&mut files, "model.json", "\"tangent_arc\"", "\"spiral\"");
    zipped::relist(&mut files, "model.json");
    let told = open_project_bytes(&zipped::zipped(&files)).unwrap_err();
    assert!(told.to_string().contains("unknown variant `spiral`"));
    // the first stroke has nothing to round or to go on from
    refuses(&vase, "round first", "needs a stroke before it", |json| {
        let strokes = at(json, "strokes/strokes").as_array_mut().unwrap();
        let round = strokes.iter().position(|s| s.get("round").is_some());
        strokes.swap(0, round.unwrap());
    });
    refuses(
        &basket,
        "uneven rows",
        "need the same rectangular grid",
        |json| {
            let rows = at(json, "rows").as_array_mut().unwrap();
            rows[1].as_array_mut().unwrap().pop();
        },
    );
    refuses(
        &bar,
        "too many seams",
        "a split part has 1 to 20 seams",
        |json| {
            let seams = at(json, "listed").as_array_mut().unwrap();
            *seams = vec![seams[0].clone(); 21];
        },
    );
    refuses(&bar, "an unknown field", "unknown field `glue`", |json| {
        let seams = at(json, "listed").as_array_mut().unwrap();
        seams[0]["glue"] = json!(true);
    });
}
