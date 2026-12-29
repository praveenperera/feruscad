//! The same authored plate through the SDK, construction model, archive and FreeCAD writer

use std::io::{Cursor, Read};

use feruscad::Printer;
use feruscad_files::parametric::{
    Depth, EdgeName, Formula, HistoryMode, IntentKind, ItemId, Key, Origin, Outcome, OutputError,
    OutputFormat, ParametricModel, PlannedFeature, PlannedLoop, PlannedOutput, PlannedPlane,
    PlannedPoint, PlannedRule, PlannedSketch, Rebuilt, Status, StepOrigin, Support, Transfer, Work,
};
use feruscad_files::{FcstdCache, read_fcstd};
use feruscad_kernel::{FaceName, v2, v3};
use feruscad_lang::{
    Job, capture,
    parametric::{Error, lower},
    source::Source,
};
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, Verdict, open_project_bytes, save_project_bytes,
};
use zip::ZipArchive;

const PLATE: &str = include_str!("fixtures/plate.fcad");

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn model() -> ParametricModel {
    let source = Source::new("plate.fcad", PLATE);
    let captured = lower(&source, key("plate")).unwrap_or_else(|error| match error {
        Error::Language(errors) => panic!(
            "{}",
            errors
                .iter()
                .map(|d| d.render(&source))
                .collect::<Vec<_>>()
                .join("\n")
        ),
        other => panic!("{other:?}"),
    });
    captured
        .into_complete()
        .unwrap()
        .with_output(PlannedOutput {
            name: key("cad"),
            format: OutputFormat::FreeCad,
        })
        .unwrap()
}

fn sdk_volume(width: u32, thick: u32) -> f64 {
    let text = PLATE
        .replace("= 60mm", &format!("= {width}mm"))
        .replace("= 10mm", &format!("= {thick}mm"));
    let source = Source::new("plate.fcad", &text);
    let result = capture::run(&Job {
        source: &source,
        sizes: &[],
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap();
    let design = result
        .design
        .unwrap_or_else(|| panic!("{:?}", result.checked.problems));
    let doc = design.document();
    assert_eq!(doc.geometry().len(), 1);
    assert_eq!(doc.construction().len(), 1);
    assert_eq!(
        doc.geometry()[0].definition,
        doc.construction()[0].definition
    );
    design.parts()[0].volume().in_mm3()
}

fn geometry(built: &Rebuilt, width: u32, thick: u32) {
    let part = built.part(&key("plate")).unwrap().single_body().unwrap();
    let (w, t) = (f64::from(width), f64::from(thick));
    let s = &part.solid;
    let x = w / 2.;
    assert_eq!(s.bounds().size(), v3(w, 40., t));
    assert_eq!(part.sketches[1].places[0].1, v2(x, 20.));
    assert_eq!(part.sketches[2].places[0].1, v2(12., 20.));
    for z in [0.01, t / 2., t - 0.01] {
        assert!(!s.contains(v3(x, 20., z)));
        assert!(s.contains(v3(x + 3.01, 20., z)));
    }
    assert!(s.contains(v3(12., 20., t - 4.001)));
    assert!(!s.contains(v3(12., 20., t - 3.999)));
    let reference = sdk_volume(width, thick);
    assert!(
        (s.volume() - reference).abs() < 1e-8,
        "{} vs {reference}",
        s.volume()
    );
}

fn edit(project: Project, name: &str, mm: f64) -> Project {
    let changed = project
        .model()
        .with_parameter(&key(name), Formula::mm(mm))
        .unwrap();
    assert!(changed.requirements().all(|(_, s)| s.is_open()));
    let edited = project.with_model(changed, Default::default()).unwrap();
    assert_ne!(edited.verifications().len(), 0);
    assert!(edited.verifications().all(|(_, s)| !s.is_current()));
    edited
}

fn reopen(project: &Project) -> Project {
    let saved = save_project_bytes(project).unwrap();
    let back = open_project_bytes(&saved.bytes).unwrap();
    assert_eq!(project.model_digest(), back.project.model_digest());
    assert_eq!(
        saved.bytes,
        save_project_bytes(&back.project).unwrap().bytes
    );
    back.project
}

fn xml(bytes: &[u8]) -> String {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn authored_edits_rebuild_reopen_and_export() {
    let first = model().rebuild().unwrap();
    geometry(&first, 60, 10);
    assert_eq!(first.model().open_requirements().count(), 0);
    let entry: FileName = "plate.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(entry.clone(), [(entry, PLATE.as_bytes().to_vec())]).unwrap(),
        model: first.model().clone(),
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let wider = edit(project, "width", 72.).rechecked().unwrap();
    geometry(&wider.model().rebuild().unwrap(), 72, 10);
    let saved = reopen(&wider);
    let thicker = edit(saved, "thick", 14.).rechecked().unwrap();
    let built = thicker.model().rebuild().unwrap();
    geometry(&built, 72, 14);
    let written = built
        .write_with_history(&key("cad"), HistoryMode::Strict)
        .unwrap();
    let text = xml(&written.bytes);
    for token in [
        "App::VarSet",
        "path=\".p_half\" expression=\"(.p_width / 2)\"",
        "Parameters.p_half",
        "Parameters.p_thick",
        "path=\".p_rounding\" expression=\".p_corner\"",
        "path=\".Radius\" expression=\"(Parameters.p_rounding) * 1 mm\"",
        "PartDesign::Pad",
        "PartDesign::Fillet",
        "path=\".Radius\"",
        "path=\".Constraints[",
        "path=\".Placement.Base.z\"",
    ] {
        assert!(text.contains(token), "{token}");
    }
    assert_eq!(text.matches("type=\"PartDesign::Pocket\"").count(), 2);
    let archive = ZipArchive::new(Cursor::new(&written.bytes)).unwrap();
    let mut shapes: Vec<_> = archive
        .file_names()
        .map(Result::unwrap)
        .filter(|name| name.ends_with(".brp"))
        .collect();
    shapes.sort_unstable();
    assert_eq!(
        shapes,
        [
            "Sketch.Shape.brp",
            "Sketch001.Shape.brp",
            "Sketch002.Shape.brp"
        ]
    );
    for (kind, count) in [(IntentKind::Sketches, 3), (IntentKind::Features, 4)] {
        assert_eq!(
            written
                .transfers
                .iter()
                .filter(|t| t.what == kind && t.outcome == Outcome::Translated)
                .count(),
            count
        );
    }
    assert!(
        written
            .transfers
            .iter()
            .any(|t| t.what == IntentKind::Requirements && t.outcome == Outcome::Unsupported)
    );
    let through = text
        .split_once("<Object name=\"Pocket\"")
        .unwrap()
        .1
        .split_once("</Object>")
        .unwrap()
        .0;
    let blind = text
        .split_once("<Object name=\"Pocket001\"")
        .unwrap()
        .1
        .split_once("</Object>")
        .unwrap()
        .0;
    assert!(through.contains("<Integer value=\"1\"/>"));
    assert!(blind.contains("<Integer value=\"0\"/>"));
    assert!(blind.contains("<Float value=\"4\"/>"));
    let edited = edit(thicker, "corner", 4.);
    let failed = reopen(&edited).rechecked().unwrap();
    let after = failed.model().rebuild().unwrap();
    assert!(after.parts()[0].volume() < built.parts()[0].volume());
    assert_eq!(
        after
            .model()
            .open_requirements()
            .filter(|(_, s)| matches!(s, Status::Failed { .. }))
            .count(),
        1
    );
    assert!(
        failed
            .verifications()
            .any(|(v, s)| s.is_current() && matches!(v.verdict(), Verdict::Fails { .. }))
    );
}

#[test]
fn unsupported_edge_refuses_strict_and_checks_the_fixed_solid() {
    let base = FaceName::feature("stock");
    let feature = PlannedFeature {
        name: key("bevel"),
        origin: StepOrigin::Authored,
        work: Work::Chamfer {
            edges: vec![EdgeName([base.side(0, 4), base.side(3, 4)])],
            size: Formula::mm(1.),
        },
    };
    let made = model()
        .with_feature(&key("plate"), feature)
        .unwrap()
        .rebuild()
        .unwrap();
    let strict = made.write_with_history(&key("cad"), HistoryMode::Strict);
    assert!(
        matches!(strict,Err(OutputError::History(ref why)) if why.contains("bevel")),
        "{strict:?}"
    );
    let file = made.write(&key("cad")).unwrap();
    assert!(
        file.transfers
            .iter()
            .any(|t| t.outcome == Outcome::Fixed && t.why.contains("broken dependency"))
    );
    let back = read_fcstd(&file.bytes).unwrap();
    let solids: Vec<_> = back
        .objects
        .iter()
        .flat_map(|o| match &o.cache {
            FcstdCache::Solids(s) => s.as_slice(),
            _ => &[],
        })
        .collect();
    assert_eq!(solids.len(), 1);
    assert!((solids[0].volume() - made.parts()[0].volume()).abs() < 1e-5);

    // a plane needs no references to edges of the fixed prefix
    let center = key("center");
    let profile = PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(48., 20.),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x: Formula::parameter(key("width")) - Formula::mm(12.),
            y: Formula::mm(20.),
        }],
        PlannedLoop::Circle {
            center,
            radius: Formula::mm(2.),
        },
        vec![],
    )
    .unwrap();
    let later = |on| PlannedFeature {
        name: key("later"),
        origin: StepOrigin::Inferred,
        work: Work::Pocket {
            on,
            sketch: profile.clone(),
            depth: Depth::Through,
        },
    };
    let next = made
        .model()
        .with_feature(
            &key("plate"),
            later(Support::Plane(PlannedPlane::xy_offset(Formula::parameter(
                key("thick"),
            )))),
        )
        .unwrap()
        .rebuild()
        .unwrap();
    let partial = next.write(&key("cad")).unwrap();
    let text = xml(&partial.bytes);
    assert!(text.contains("PartDesign::Feature"));
    assert_eq!(text.matches("type=\"PartDesign::Pocket\"").count(), 1);
    assert!(
        partial
            .transfers
            .iter()
            .any(|t| t.origin == Origin::Inferred
                && t.outcome == Outcome::Translated
                && t.why.contains("inferred"))
    );
    assert!(
        partial
            .transfers
            .iter()
            .any(|t| t.what == IntentKind::Geometry && t.why.contains("intermediate"))
    );
    let dependent = made
        .model()
        .with_feature(&key("plate"), later(Support::Face(base.end())))
        .unwrap()
        .rebuild()
        .unwrap();
    let final_only = dependent.write(&key("cad")).unwrap();
    assert!(!xml(&final_only.bytes).contains("PartDesign::Pocket"));
    assert!(
        final_only
            .transfers
            .iter()
            .any(|t| t.why.contains("broken dependency: sketch support"))
    );
}

#[test]
fn compound_tool_round_trips_with_independent_stages() {
    let text = include_str!("../../lang/tests/parametric/compound.fcad");
    let source = Source::new("tool.fcad", text);
    let model = lower(&source, key("hollow"))
        .unwrap()
        .into_complete()
        .unwrap();
    let blank = model
        .feature_id(&key("pin"), &key("pin"), &key("blank"))
        .unwrap();
    let model = model
        .with_note(Transfer {
            of: ItemId::Feature(blank),
            what: IntentKind::Features,
            origin: Origin::Inferred,
            outcome: Outcome::Translated,
            why: "tool stock".into(),
        })
        .unwrap();
    let entry: FileName = "tool.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(entry.clone(), [(entry, text.as_bytes().to_vec())]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let saved = reopen(&project);
    let blank = saved
        .model()
        .feature_id(&key("pin"), &key("pin"), &key("blank"))
        .unwrap();
    assert!(
        saved
            .model()
            .transfers()
            .iter()
            .any(|note| note.of == ItemId::Feature(blank) && note.why == "tool stock")
    );
    let wider = saved
        .model()
        .with_parameter(&key("width"), Formula::mm(16.))
        .unwrap()
        .rebuild()
        .unwrap();
    let pin = wider.part(&key("pin")).unwrap().single_body().unwrap();
    assert_eq!(pin.stage_count(), 2);
    assert_eq!(pin.tool(&key("step_1")).unwrap().stage_count(), 2);
    assert!((pin.solid.volume() - 832.).abs() < 1e-5);
}

#[test]
fn project_keeps_live_profiles_motion_and_print_orientation() {
    let text = r#"//! Moving base
/// Depth below sketch
input drop: Length = 4mm in 2mm..=8mm
/// Rotation
input spin: Angle = 20deg in 0deg..=90deg
fn build() -> Result<Design> {
    let w = 20mm + sqrt(drop * drop)
    let r = min(2mm, max(1mm, drop / 3))
    let outline = rounded_rectangle(width: w, height: 16mm, radius: r, at: polar(radius: 1mm, angle: spin))?
    let pin = cylinder_along(radius: 1mm, from: (0mm,0mm,-1mm), to: (1mm,0mm,drop))?
    let body = outline.extrude(-drop)?.join(pin)?
    let by = turn(spin, around: Z).then((drop * cos(spin), drop * sin(spin), drop * tan(spin)))
    design(parts: [part("base", body.moved(by)?, print: turn(sqrt(spin * spin), around: X))?])
}"#;
    let model = lower(&Source::new("moving.fcad", text), key("moving"))
        .unwrap()
        .into_complete()
        .unwrap();
    let entry: FileName = "moving.fcad".parse().unwrap();
    let saved = Project::new(ProjectParts {
        sources: Sources::new(entry.clone(), [(entry, text.as_bytes().to_vec())]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let back = reopen(&saved);
    let original = saved.model().rebuild().unwrap();
    let edited = back
        .model()
        .with_parameter_renamed(&key("spin"), &key("angle"))
        .unwrap()
        .with_parameter(&key("angle"), Formula::degrees(45.))
        .unwrap()
        .with_parameter(&key("drop"), Formula::mm(6.))
        .unwrap()
        .rebuild()
        .unwrap();
    let part = &edited.parts()[0];
    let direction = part.print.unwrap().point(v3(0., 1., 0.));
    assert!((direction.z - 0.5_f64.sqrt()).abs() < 1e-12);
    let solid = &part.single_body().unwrap().solid;
    assert!(solid.volume() > original.parts()[0].single_body().unwrap().solid.volume());
    assert!(solid.bounds().low.z.abs() < 1e-8);
}

#[test]
fn project_preserves_drill_entry_and_primitive_height_limits() {
    let text = r#"//! Signed drill stock and a cylindrical tool
/// Pad height
input h: Length = 5mm in -5mm..=10mm
/// Tool height
input travel: Length = 9mm in -10mm..=12mm
fn build() -> Result<Design> {
    let stock = rectangle(width: 10mm, height: 8mm)?.extrude(h)?
    let slot = cylinder(radius: 1mm, height: travel, at: (3mm,0mm,-4mm))?
    let body = stock.cut(slot)?.drill(at: (0mm,0mm,h), way: -Z, radius: 1mm)?
    design(parts: [part("pin", body)?])
}"#;
    let model = lower(&Source::new("holes.fcad", text), key("holes"))
        .unwrap()
        .into_complete()
        .unwrap();
    let entry: FileName = "holes.fcad".parse().unwrap();
    let back = reopen(
        &Project::new(ProjectParts {
            sources: Sources::new(entry.clone(), [(entry, text.as_bytes().to_vec())]).unwrap(),
            model,
            imports: Default::default(),
            metadata: Default::default(),
        })
        .unwrap(),
    );
    let model = back
        .model()
        .with_parameter_renamed(&key("travel"), &key("length"))
        .unwrap();
    let built = model
        .with_parameter(&key("h"), Formula::mm(-4.))
        .unwrap()
        .rebuild()
        .unwrap();
    let solid = &built.parts()[0].single_body().unwrap().solid;
    assert!(solid.contains(v3(-2., 0., -2.)));
    assert!(!solid.contains(v3(0., 0., -2.)));
    assert!(!solid.contains(v3(3., 0., -2.)));
    for length in [0., -4.] {
        let why = model
            .with_parameter(&key("length"), Formula::mm(length))
            .unwrap_err();
        assert!(why.to_string().contains("length must be a positive length"));
    }
}
